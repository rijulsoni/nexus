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
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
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
    let Some(video) = (unsafe { AVMediaTypeVideo }) else {
        return tell(false);
    };
    // SAFETY: valid objects, and macOS keeps the block for as long as it needs it.
    unsafe {
        match AVCaptureDevice::authorizationStatusForMediaType(video) {
            AVAuthorizationStatus::Authorized => tell(true),
            AVAuthorizationStatus::NotDetermined => {
                let answered = RcBlock::new(move |granted: Bool| tell(granted.as_bool()));
                AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &answered);
            }
            _ => tell(false),
        }
    }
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
    /// `give` gets every frame, or the reason why there are no more. It may wait, and returns
    /// false once nobody is watching.
    pub fn start(give: impl FnMut(Result<Frame, String>) -> bool + Send + 'static) -> Self {
        let slot = Arc::new(Slot::default());
        let shared = slot.clone();
        std::thread::spawn(move || {
            let mut give = give;
            if let Err(reason) = share(&shared, &mut give) {
                give(Err(reason));
            }
        });
        Self(slot)
    }
}

fn share(
    slot: &Arc<Slot>,
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
) -> Result<(), String> {
    let _camera = Camera::start(slot)?;
    pump(slot, 0, WHOLE, &mut |_| {}, give).map(drop)
}

struct Camera(
    Retained<AVCaptureSession>,
    #[allow(dead_code)] Retained<Output>,
);
impl Camera {
    fn start(slot: &Arc<Slot>) -> Result<Self, String> {
        let output = Output::alloc().set_ivars(slot.clone());
        // SAFETY: init of NSObject.
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        // SAFETY: valid objects and constants of the frameworks throughout, and each part is
        // only added after the session said that it can take it.
        unsafe {
            let video = AVMediaTypeVideo.ok_or(NONE)?;
            let device = AVCaptureDevice::defaultDeviceWithMediaType(video).ok_or(NONE)?;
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
