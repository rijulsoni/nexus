//! Hands the camera of another computer to the programs of this Mac. Only a signed system
//! extension can add a camera to macOS, and NEXUS has none. The virtual camera of OBS is one, and
//! it takes pictures from any program. NEXUS gives it the video when the user has installed it.
use crate::video::units;
use nexus_control::Frame;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMBlockBufferAssureMemoryNowFlag, kCMTimeInvalid, CMBlockBuffer, CMClock, CMFormatDescription,
    CMSampleBuffer, CMSampleTimingInfo, CMSimpleQueue, CMTime,
    CMVideoFormatDescriptionCreateForImageBuffer,
    CMVideoFormatDescriptionCreateFromH264ParameterSets,
};
use objc2_core_video::{
    kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, CVImageBuffer, CVPixelBuffer,
    CVPixelBufferPool,
};
use objc2_video_toolbox::{
    kVTPixelTransferPropertyKey_ScalingMode, kVTScalingMode_Letterbox, VTDecodeFrameFlags,
    VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord, VTDecompressionSession,
    VTPixelTransferSession, VTSessionSetProperty,
};
use std::{
    ffi::c_void,
    ptr::{null, null_mut, NonNull},
    sync::mpsc::Receiver,
};

/// What other programs call it.
pub const NAME: &str = "OBS Virtual Camera";
/// The same on every Mac.
const OBS: &str = "7626645E-4425-469E-9D8B-97E0FA59AC75";
/// The only form that it says it has.
const SIZE: (i32, i32) = (1920, 1080);
const BGRA: i32 = i32::from_be_bytes(*b"BGRA");
const SEQUENCE: u8 = 7;
const PICTURE: u8 = 8;
const DELIMITER: u8 = 9;

const SYSTEM: u32 = 1;
const DEVICES: u32 = u32::from_be_bytes(*b"dev#");
const UID: u32 = u32::from_be_bytes(*b"uid ");
const STREAMS: u32 = u32::from_be_bytes(*b"stm#");
const DIRECTION: u32 = u32::from_be_bytes(*b"sdir");
const GLOBAL: u32 = u32::from_be_bytes(*b"glob");
/// The direction of a stream that takes pictures.
const TAKES: u32 = 0;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}
type Altered = unsafe extern "C-unwind" fn(u32, *mut c_void, *mut c_void);
#[link(name = "CoreMediaIO", kind = "framework")]
extern "C-unwind" {
    fn CMIOObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        used: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn CMIOStreamCopyBufferQueue(
        stream: u32,
        altered: Altered,
        context: *mut c_void,
        queue: *mut *mut CMSimpleQueue,
    ) -> i32;
    fn CMIODeviceStartStream(device: u32, stream: u32) -> i32;
    fn CMIODeviceStopStream(device: u32, stream: u32) -> i32;
}

fn address(selector: u32) -> Address {
    Address {
        selector,
        scope: GLOBAL,
        element: 0,
    }
}

/// A property that is a list of numbers, or a single one.
fn numbers(object: u32, selector: u32) -> Vec<u32> {
    let address = address(selector);
    let (mut size, mut used) = (0, 0);
    // SAFETY: the list has as much room as the call is told, and `used` is no more than that.
    unsafe {
        if CMIOObjectGetPropertyDataSize(object, &address, 0, null(), &mut size) != 0 {
            return Vec::new();
        }
        let mut list = vec![0u32; size as usize / 4];
        let size = (list.len() * 4) as u32;
        let to = list.as_mut_ptr().cast();
        if CMIOObjectGetPropertyData(object, &address, 0, null(), size, &mut used, to) != 0 {
            return Vec::new();
        }
        list.truncate(used as usize / 4);
        list
    }
}

fn uid(device: u32) -> Option<String> {
    let mut text: *mut CFString = null_mut();
    let mut used = 0;
    // SAFETY: this property is one string, which is ours to release.
    unsafe {
        let status = CMIOObjectGetPropertyData(
            device,
            &address(UID),
            0,
            null(),
            size_of::<*mut CFString>() as u32,
            &mut used,
            (&raw mut text).cast(),
        );
        let text = NonNull::new(text).filter(|_| status == 0)?;
        Some(CFRetained::from_raw(text).to_string())
    }
}

/// The device and its stream that takes pictures.
fn find() -> Option<(u32, u32)> {
    let mut devices = numbers(SYSTEM, DEVICES).into_iter();
    let device = devices.find(|device| uid(*device).as_deref() == Some(OBS))?;
    let streams = numbers(device, STREAMS);
    let taking = |stream: &&u32| numbers(**stream, DIRECTION) == [TAKES];
    // It has two, and the second is the one if they do not say.
    let stream = streams.iter().find(taking).or(streams.get(1))?;
    Some((device, *stream))
}

/// Whether the virtual camera of OBS is on this Mac, and allowed by the user.
pub fn installed() -> bool {
    find().is_some()
}

pub struct Webcam;
impl Webcam {
    /// Shows the video until there is no more, and calls `ready` once programs can see it.
    pub fn run(frames: &Receiver<Frame>, ready: impl FnOnce()) -> Result<(), String> {
        let camera = Camera::start()?;
        let fitter = Fitter::new()?;
        ready();
        let mut decoder = None;
        while let Ok(frame) = frames.recv() {
            match decode(&mut decoder, &frame) {
                Ok(Some(picture)) => {
                    let fitted = fitter.fit(&picture)?;
                    camera.show(&fitted)?;
                }
                Ok(None) => {}
                // The next whole picture begins anew.
                Err(_) => decoder = None,
            }
        }
        Ok(())
    }
}

struct Camera {
    device: u32,
    stream: u32,
    queue: CFRetained<CMSimpleQueue>,
}
impl Camera {
    fn start() -> Result<Self, String> {
        // macOS wants to call something whenever a picture was taken.
        unsafe extern "C-unwind" fn altered(_: u32, _: *mut c_void, _: *mut c_void) {}
        let (device, stream) = find().ok_or("The virtual camera of OBS is not installed.")?;
        let mut queue = null_mut();
        // SAFETY: `altered` fits and uses no context. The queue is ours to release.
        unsafe {
            let status = CMIOStreamCopyBufferQueue(stream, altered, null_mut(), &mut queue);
            let queue = NonNull::new(queue).filter(|_| status == 0).ok_or_else(|| {
                format!("The virtual camera of OBS takes no pictures ({status}).")
            })?;
            let queue = CFRetained::from_raw(queue);
            match CMIODeviceStartStream(device, stream) {
                0 => Ok(Self {
                    device,
                    stream,
                    queue,
                }),
                status => Err(format!(
                    "The virtual camera of OBS did not start ({status}). Close OBS, then try again."
                )),
            }
        }
    }

    /// Leaves the picture out if the one before still waits.
    fn show(&self, picture: &CVPixelBuffer) -> Result<(), String> {
        let sample = sample_of(picture)?;
        let sample = CFRetained::into_raw(sample);
        // SAFETY: the queue holds samples, and whoever takes one releases it.
        unsafe {
            if self.queue.enqueue(sample.cast()) != 0 {
                drop(CFRetained::from_raw(sample));
            }
        }
        Ok(())
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: started once in `start`. OBS shows its own picture again.
        unsafe { CMIODeviceStopStream(self.device, self.stream) };
    }
}

fn check(status: i32, what: &str) -> Result<(), String> {
    match status {
        0 => Ok(()),
        _ => Err(format!("This Mac cannot {what} ({status}).")),
    }
}

/// Takes over what a call of the frameworks has made.
///
/// # Safety
/// The object must be ours to release.
unsafe fn made<T: objc2_core_foundation::Type>(
    object: *mut T,
    status: i32,
    what: &str,
) -> Result<CFRetained<T>, String> {
    check(status, what)?;
    let object = NonNull::new(object).ok_or_else(|| format!("This Mac cannot {what}."))?;
    // SAFETY: as the caller promises.
    Ok(unsafe { CFRetained::from_raw(object) })
}

/// A picture with the time of now.
fn sample_of(picture: &CVPixelBuffer) -> Result<CFRetained<CMSampleBuffer>, String> {
    const WHAT: &str = "hand over pictures";
    let mut format = null();
    let mut sample = null_mut();
    // SAFETY: valid objects, and places that are valid to write.
    unsafe {
        let status =
            CMVideoFormatDescriptionCreateForImageBuffer(None, picture, NonNull::from(&mut format));
        let format = made(format.cast_mut(), status, WHAT)?;
        let mut timing = CMSampleTimingInfo {
            duration: kCMTimeInvalid,
            presentationTimeStamp: CMClock::host_time_clock().time(),
            decodeTimeStamp: kCMTimeInvalid,
        };
        let status = CMSampleBuffer::create_ready_with_image_buffer(
            None,
            picture,
            &format,
            NonNull::from(&mut timing),
            NonNull::from(&mut sample),
        );
        made(sample, status, WHAT)
    }
}

/// Which pictures a pool or a decoder should make. Another process must be able to see them.
fn wishes(size: Option<(i32, i32)>) -> CFRetained<CFDictionary<CFString, CFType>> {
    let none = CFDictionary::<CFString, CFType>::from_slices(&[], &[]);
    let number = CFNumber::new_i32;
    let (form, width, height) = (
        number(BGRA),
        number(size.map_or(0, |size| size.0)),
        number(size.map_or(0, |size| size.1)),
    );
    // SAFETY: constants of the framework.
    let (shared, format, wide, high) = unsafe {
        (
            kCVPixelBufferIOSurfacePropertiesKey,
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
        )
    };
    let none: &CFType = &none;
    match size {
        None => CFDictionary::from_slices(&[shared], &[none]),
        Some(_) => CFDictionary::from_slices(
            &[shared, format, wide, high],
            &[none, &form, &width, &height],
        ),
    }
}

/// Brings pictures of any shape to the form of the camera, with black bars where they do not fill
/// it.
struct Fitter {
    pool: CFRetained<CVPixelBufferPool>,
    session: CFRetained<VTPixelTransferSession>,
}
impl Fitter {
    fn new() -> Result<Self, String> {
        const WHAT: &str = "scale pictures";
        let (mut pool, mut session) = (null_mut(), null_mut());
        // SAFETY: valid objects, places that are valid to write, and constants.
        unsafe {
            let status = CVPixelBufferPool::create(
                None,
                None,
                Some(wishes(Some(SIZE)).as_opaque()),
                NonNull::from(&mut pool),
            );
            let pool = made(pool, status, WHAT)?;
            let status = VTPixelTransferSession::create(None, NonNull::from(&mut session));
            let session = made(session, status, WHAT)?;
            let status = VTSessionSetProperty(
                &session,
                kVTPixelTransferPropertyKey_ScalingMode,
                Some(kVTScalingMode_Letterbox),
            );
            check(status, WHAT)?;
            Ok(Self { pool, session })
        }
    }
    fn fit(&self, picture: &CVPixelBuffer) -> Result<CFRetained<CVPixelBuffer>, String> {
        const WHAT: &str = "scale pictures";
        let mut fitted = null_mut();
        // SAFETY: valid objects, and a place that is valid to write.
        unsafe {
            let status = CVPixelBufferPool::create_pixel_buffer(
                None,
                &self.pool,
                NonNull::from(&mut fitted),
            );
            let fitted = made(fitted, status, WHAT)?;
            check(self.session.transfer_image(picture, &fitted), WHAT)?;
            Ok(fitted)
        }
    }
}
impl Drop for Fitter {
    fn drop(&mut self) {
        // SAFETY: nobody else uses the session.
        unsafe { self.session.invalidate() };
    }
}

struct Decoder {
    /// What the video says about itself. A new session is needed once that changes.
    about: [Vec<u8>; 2],
    format: CFRetained<CMFormatDescription>,
    session: CFRetained<VTDecompressionSession>,
}
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: nobody else uses the session.
        unsafe { self.session.invalidate() };
    }
}

type Decoded = Option<CFRetained<CVPixelBuffer>>;
unsafe extern "C-unwind" fn decoded(
    _: *mut c_void,
    place: *mut c_void,
    status: i32,
    _: VTDecodeInfoFlags,
    picture: *mut CVImageBuffer,
    _: CMTime,
    _: CMTime,
) {
    // SAFETY: the place that `Decoder::decode` passes, which waits for this call.
    let place = unsafe { &mut *place.cast::<Decoded>() };
    // SAFETY: valid or null, and kept for longer than this call.
    *place = NonNull::new(picture)
        .filter(|_| status == 0)
        .map(|picture| unsafe { CFRetained::retain(picture) });
}

/// Decodes one picture. Absent before the first whole one.
fn decode(decoder: &mut Option<Decoder>, frame: &Frame) -> Result<Decoded, String> {
    let mut about = [Vec::new(), Vec::new()];
    // With the length of each unit before it, in place of a start code.
    let mut data = Vec::with_capacity(frame.data.len() + 16);
    for unit in units(&frame.data) {
        match unit[0] & 0x1F {
            SEQUENCE => about[0] = unit.to_vec(),
            PICTURE => about[1] = unit.to_vec(),
            DELIMITER => {}
            _ => {
                data.extend((unit.len() as u32).to_be_bytes());
                data.extend(unit);
            }
        }
    }
    let complete = about.iter().all(|set| !set.is_empty());
    if complete && decoder.as_ref().is_none_or(|now| now.about != about) {
        *decoder = Some(Decoder::new(about)?);
    }
    match decoder {
        Some(now) if !data.is_empty() => now.decode(&data),
        _ => Ok(None),
    }
}

impl Decoder {
    fn new(about: [Vec<u8>; 2]) -> Result<Self, String> {
        const WHAT: &str = "decode the camera of the other computer";
        let starts: [NonNull<u8>; 2] = about
            .each_ref()
            .map(|set| NonNull::from(set.as_slice()).cast());
        let sizes = about.each_ref().map(Vec::len);
        let (mut format, mut session) = (null(), null_mut());
        // SAFETY: both lists have two entries that stay until the call returns, and none of them is
        // empty. `decoded` fits.
        unsafe {
            let status = CMVideoFormatDescriptionCreateFromH264ParameterSets(
                None,
                2,
                NonNull::from(&starts).cast(),
                NonNull::from(&sizes).cast(),
                4,
                NonNull::from(&mut format),
            );
            let format = made(format.cast_mut(), status, WHAT)?;
            let tell = VTDecompressionOutputCallbackRecord {
                decompressionOutputCallback: Some(decoded),
                decompressionOutputRefCon: null_mut(),
            };
            let status = VTDecompressionSession::create(
                None,
                &format,
                None,
                Some(wishes(None).as_opaque()),
                &tell,
                NonNull::from(&mut session),
            );
            let session = made(session, status, WHAT)?;
            Ok(Self {
                about,
                format,
                session,
            })
        }
    }

    fn decode(&self, data: &[u8]) -> Result<Decoded, String> {
        const WHAT: &str = "decode a picture";
        let (mut block, mut sample) = (null_mut(), null_mut());
        let mut picture: Decoded = None;
        let size = data.len();
        // SAFETY: macOS makes the memory of the block, which is as large as the data. Without a
        // flag for it, decoding is over when the call returns, and so is the use of `picture`.
        unsafe {
            let status = CMBlockBuffer::create_with_memory_block(
                None,
                null_mut(),
                size,
                None,
                null(),
                0,
                size,
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            );
            let block = made(block, status, WHAT)?;
            let from = NonNull::from(data).cast();
            check(
                CMBlockBuffer::replace_data_bytes(from, &block, 0, size),
                WHAT,
            )?;
            let status = CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&self.format),
                1,
                0,
                null(),
                1,
                &size,
                NonNull::from(&mut sample),
            );
            let sample = made(sample, status, WHAT)?;
            let place = (&raw mut picture).cast();
            let flags = VTDecodeFrameFlags(0);
            let status = self.session.decode_frame(&sample, flags, place, null_mut());
            check(status, WHAT)?;
        }
        picture
            .map(Some)
            .ok_or_else(|| format!("This Mac cannot {WHAT}."))
    }
}

#[cfg(test)]
mod tests {
    //! These decode drawn pictures. No camera is turned on, and OBS is never given anything.
    use super::*;
    use crate::mac_screen::tests::{drawn, video};
    use objc2_core_video::{
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
        CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress,
    };

    /// Blue, green and red at a place.
    fn colour(picture: &CVPixelBuffer, x: usize, y: usize) -> [u8; 3] {
        unsafe {
            CVPixelBufferLockBaseAddress(picture, CVPixelBufferLockFlags(1));
            let row = CVPixelBufferGetBytesPerRow(picture);
            let start = CVPixelBufferGetBaseAddress(picture).cast::<u8>();
            let found = start.add(y * row + x * 4).cast::<[u8; 3]>().read();
            CVPixelBufferUnlockBaseAddress(picture, CVPixelBufferLockFlags(1));
            found
        }
    }

    #[test]
    fn video_becomes_pictures_of_the_camera() {
        // Half as wide as high, so there are bars at the sides. The white one moves.
        let Some(frames) = video((360, 720), &[0, 100, 200, 300]) else {
            return;
        };
        let fitter = Fitter::new().unwrap();
        let mut decoder = None;
        // One that needs others before it cannot be the first.
        assert!(decode(&mut decoder, &frames[1]).unwrap().is_none());
        for (at, frame) in frames.iter().enumerate() {
            let picture = decode(&mut decoder, frame).unwrap();
            let fitted = fitter.fit(&picture.expect("one at once")).unwrap();
            assert_eq!(CVPixelBufferGetWidth(&fitted), 1920);
            assert_eq!(CVPixelBufferGetHeight(&fitted), 1080);
            let bright = |x| colour(&fitted, x, 540)[1];
            assert!(bright(300) < 20 && bright(1600) < 20, "black bars");
            // 1.5 times as large, from 690 on.
            let bar = 690 + (at * 100 + 20) * 3 / 2;
            assert!(bright(bar) > 220, "{at} {}", bright(bar));
            let grey = colour(&fitted, 690 + (at * 100 + 70) % 360 * 3 / 2, 540);
            assert!(
                grey.iter().all(|part| (110..150).contains(part)),
                "{grey:?}"
            );
        }
        let broken = Frame {
            key: false,
            data: vec![0, 0, 0, 1, 0x41, 1, 2, 3],
        };
        let _ = decode(&mut decoder, &broken);
        decoder = None;
        assert!(decode(&mut decoder, &frames[0]).unwrap().is_some());
    }

    #[test]
    fn a_picture_can_be_handed_over() {
        let sample = sample_of(&drawn(640, 400, 0)).unwrap();
        assert!(unsafe { sample.image_buffer() }.is_some());
        assert!(unsafe { sample.presentation_time_stamp() }.value > 0);
    }

    #[test]
    fn the_cameras_of_this_mac_can_be_looked_through() {
        for device in numbers(SYSTEM, DEVICES) {
            assert!(uid(device).is_some_and(|uid| !uid.is_empty()));
        }
        assert_eq!(installed(), find().is_some());
        assert!(numbers(SYSTEM, u32::from_be_bytes(*b"none")).is_empty());
    }
}
