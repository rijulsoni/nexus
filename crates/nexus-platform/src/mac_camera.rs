//! Turns what the camera of this Mac sees into H.264 video, with the encoder of the screen.
use crate::mac_screen::{pump, Picture, Slot};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use nexus_control::Frame;
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
    AnyThread, DefinedClass,
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureSessionPreset1280x720, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString};
use std::sync::Arc;

/// A whole picture every two seconds at most, so that a viewer can begin at any time.
const WHOLE: i32 = 60;
const NONE: &str = "this Mac has no camera";

/// Ask macOS whether the camera may be used. `tell` runs once the user has decided, or at once if
/// that was before.
pub fn ask_for_camera(tell: impl Fn(bool) + 'static) {
    // SAFETY: a constant of the framework.
    ask(unsafe { AVMediaTypeVideo }, tell);
}
/// The same for the microphone.
pub fn ask_for_microphone(tell: impl Fn(bool) + 'static) {
    // SAFETY: a constant of the framework.
    ask(unsafe { AVMediaTypeAudio }, tell);
}
fn ask(what: Option<&AVMediaType>, tell: impl Fn(bool) + 'static) {
    let Some(what) = what else {
        return tell(false);
    };
    // SAFETY: valid objects, and macOS keeps the block for as long as it needs it.
    unsafe {
        match AVCaptureDevice::authorizationStatusForMediaType(what) {
            AVAuthorizationStatus::Authorized => tell(true),
            AVAuthorizationStatus::NotDetermined => {
                let answered = RcBlock::new(move |granted: Bool| tell(granted.as_bool()));
                AVCaptureDevice::requestAccessForMediaType_completionHandler(what, &answered);
            }
            _ => tell(false),
        }
    }
}

/// The cameras of this Mac, each with what macOS calls it and its name, the usual one first. Turns
/// none on.
pub fn cameras() -> Vec<(String, String)> {
    // SAFETY: a constant of the framework, and valid objects.
    let mut all = unsafe {
        let Some(video) = AVMediaTypeVideo else {
            return Vec::new();
        };
        let usual = AVCaptureDevice::defaultDeviceWithMediaType(video);
        let usual = usual.map(|device| device.uniqueID().to_string());
        // Its replacement wants a list of kinds, and leaves out those that it does not name.
        #[allow(deprecated)]
        let all = AVCaptureDevice::devicesWithMediaType(video);
        let named = |device: Retained<AVCaptureDevice>| {
            let id = device.uniqueID().to_string();
            (
                usual.as_ref() != Some(&id),
                id,
                device.localizedName().to_string(),
            )
        };
        all.iter().map(named).collect::<Vec<_>>()
    };
    all.sort_by_key(|(other, ..)| *other);
    all.into_iter().map(|(_, id, name)| (id, name)).collect()
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "NexusCameraOutput"]
    #[ivars = Arc<Slot>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Output {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn output(&self, _: &AVCaptureOutput, sample: &CMSampleBuffer, _: &AVCaptureConnection) {
            // SAFETY: the sample is valid.
            if let Some(picture) = unsafe { sample.image_buffer() } {
                self.ivars().change(|state| state.picture = Some(Picture(picture)));
            }
        }
    }
);

/// The camera is on until this is dropped.
pub struct CameraShare(Arc<Slot>);
impl Drop for CameraShare {
    fn drop(&mut self) {
        self.0.change(|state| state.stop = true);
    }
}
impl CameraShare {
    /// Turns on the camera that macOS calls `id`, or the usual one. `give` gets every frame, or the
    /// reason why there are no more. It may wait, and returns false once nobody is watching.
    pub fn start(
        id: Option<String>,
        give: impl FnMut(Result<Frame, String>) -> bool + Send + 'static,
    ) -> Self {
        let slot = Arc::new(Slot::default());
        let shared = slot.clone();
        std::thread::spawn(move || {
            let mut give = give;
            if let Err(reason) = share(&shared, id.as_deref(), &mut give) {
                give(Err(reason));
            }
        });
        Self(slot)
    }
}

fn share(
    slot: &Arc<Slot>,
    id: Option<&str>,
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
) -> Result<(), String> {
    let _camera = Camera::start(slot, id)?;
    pump(slot, 0, WHOLE, &mut |_| {}, give).map(drop)
}

struct Camera(
    Retained<AVCaptureSession>,
    #[allow(dead_code)] Retained<Output>,
);
impl Camera {
    fn start(slot: &Arc<Slot>, id: Option<&str>) -> Result<Self, String> {
        let output = Output::alloc().set_ivars(slot.clone());
        // SAFETY: init of NSObject.
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        // SAFETY: valid objects and constants of the frameworks throughout, and each part is
        // only added after the session said that it can take it.
        unsafe {
            let video = AVMediaTypeVideo.ok_or(NONE)?;
            let device = match id {
                Some(id) => AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id))
                    .ok_or("that camera is not there any more")?,
                None => AVCaptureDevice::defaultDeviceWithMediaType(video).ok_or(NONE)?,
            };
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|error| error.localizedDescription().to_string())?;
            let pictures = AVCaptureVideoDataOutput::new();
            let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
            let key: &NSString = kCVPixelBufferPixelFormatTypeKey.as_ref();
            let format: &AnyObject = &format;
            pictures.setVideoSettings(Some(&NSDictionary::from_slices(&[key], &[format])));
            pictures.setAlwaysDiscardsLateVideoFrames(true);
            pictures.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*output)),
                Some(&DispatchQueue::new("org.nexus.camera", None)),
            );
            let session = AVCaptureSession::new();
            if session.canSetSessionPreset(AVCaptureSessionPreset1280x720) {
                session.setSessionPreset(AVCaptureSessionPreset1280x720);
            }
            if !session.canAddInput(&input) || !session.canAddOutput(&pictures) {
                return Err("the camera is not ready".into());
            }
            session.addInput(&input);
            session.addOutput(&pictures);
            session.startRunning();
            Ok(Self(session, output))
        }
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: a valid object.
        unsafe { self.0.stopRunning() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns none on, and computers without a camera have an empty list.
    #[test]
    fn cameras_are_named() {
        let all = cameras();
        println!("{} cameras", all.len());
        assert!(all
            .iter()
            .all(|(id, name)| !id.is_empty() && !name.is_empty()));
    }
}
