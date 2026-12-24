//! Turns the main display of this Mac into H.264 video. ScreenCaptureKit takes the pictures
//! and the video chip encodes them. Only the newest picture waits, so a slow network makes
//! the video less smooth but never late.
use crate::{
    mac_extra::Extra,
    mac_input::numbered,
    sound::{from_floats, RATE as RATE_OF_SOUND},
    video::{bits, fit, Room, AGAIN, EXTRA, PAUSE, RATE, START, USUAL},
};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use nexus_control::Frame;
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, AnyThread, DefinedClass,
};
use objc2_core_audio_types::{kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved};
use objc2_core_foundation::{
    kCFBooleanFalse, kCFBooleanTrue, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_media::{
    kCMTimeInvalid, CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription,
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
};
use objc2_core_video::{
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, CVPixelBuffer, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth,
};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamOutput, SCStreamOutputType, SCWindow,
};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTProfileLevel_H264_High_AutoLevel,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl, VTCompressionSession,
    VTEncodeInfoFlags, VTSessionSetProperty,
};
use std::{
    ffi::c_void,
    ptr::{null_mut, NonNull},
    sync::{mpsc, Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Displays count points, of which most have two pixels.
const DENSE: f64 = 2.;
const H264: u32 = u32::from_be_bytes(*b"avc1");
/// Brightness and colour apart, as encoders want it.
const NV12: u32 = u32::from_be_bytes(*b"420v");
/// Nothing gets lost on the way, so whole pictures are hardly needed. Each one is large enough to
/// be felt as a hitch.
const WHOLE: i32 = RATE * 60;
const PATIENCE: Duration = Duration::from_secs(10);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: &'static CFString;
    static kCGDisplayStreamYCbCrMatrix_ITU_R_709_2: &'static CFString;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// Whether macOS lets this program see the screen. With `prompt` it asks the user, once.
pub fn may_see_screen(prompt: bool) -> bool {
    // SAFETY: neither takes an argument.
    unsafe { CGPreflightScreenCaptureAccess() || (prompt && CGRequestScreenCaptureAccess()) }
}

/// A picture that is safe to hand to another thread.
pub(crate) struct Picture(pub CFRetained<CVPixelBuffer>);
// SAFETY: Core Video counts references atomically, and nobody writes to the picture any more.
unsafe impl Send for Picture {}

#[derive(Default)]
pub(crate) struct Slot {
    state: Mutex<Waiting>,
    changed: Condvar,
}
#[derive(Default)]
pub(crate) struct Waiting {
    pub picture: Option<Picture>,
    room: Option<Room>,
    share: Option<f32>,
    failed: Option<String>,
    pub stop: bool,
}
enum Next {
    Picture(Picture),
    /// The viewer has that much room now.
    Room(Room),
    /// The network carries that share of the usual data now.
    Share(f32),
    /// Nothing changed for a while.
    Same,
    Stop,
}
impl Slot {
    fn state(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
    pub fn change(&self, how: impl FnOnce(&mut Waiting)) {
        how(&mut self.state());
        self.changed.notify_all();
    }
    /// Waits for the next picture, but no longer than `patience` if there is one.
    fn next(&self, patience: Option<Duration>) -> Result<Next, String> {
        let until = patience.map(|patience| Instant::now() + patience);
        let mut state = self.state();
        loop {
            if state.stop {
                return Ok(Next::Stop);
            }
            if let Some(reason) = state.failed.take() {
                return Err(reason);
            }
            if let Some(room) = state.room.take() {
                return Ok(Next::Room(room));
            }
            if let Some(share) = state.share.take() {
                return Ok(Next::Share(share));
            }
            if let Some(picture) = state.picture.take() {
                return Ok(Next::Picture(picture));
            }
            let Some(until) = until else {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(|error| error.into_inner());
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Next::Same);
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }
}

/// Gets what this Mac plays. Must not wait.
type Hear = dyn Fn(Vec<u8>) + Send + Sync;

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "NexusScreenOutput"]
    #[ivars = (Arc<Slot>, Arc<Hear>)]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Audio {
                if let Some(sound) = sound_of(sample) {
                    self.ivars().1(sound);
                }
                return;
            }
            // SAFETY: the sample is valid. One without a picture says that nothing changed.
            if let Some(picture) = unsafe { sample.image_buffer() } {
                self.ivars().0.change(|state| state.picture = Some(Picture(picture)));
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, error: &NSError) {
            let reason = error.localizedDescription().to_string();
            self.ivars().0.change(|state| state.failed = Some(reason));
        }
    }
);

/// Shows the screen until dropped.
pub struct ScreenShare(Arc<Slot>);
impl Drop for ScreenShare {
    fn drop(&mut self) {
        self.0.change(|state| state.stop = true);
    }
}

impl ScreenShare {
    /// Makes the pictures fit into so many pixels. Those that the viewer need not scale are the
    /// sharpest, and smaller ones are also faster.
    pub fn resize(&self, room: Room) {
        self.0.change(|state| state.room = Some(room));
    }
    /// How much of the usual data each picture may take, up to 1. For slow networks.
    pub fn quality(&self, share: f32) {
        self.0.change(|state| state.share = Some(share));
    }
    /// `give` gets every frame, or the reason why there are no more. It may wait, and returns
    /// false once nobody is watching. `hear` gets what this Mac plays, and must not wait.
    pub fn start(
        give: impl FnMut(Result<Frame, String>) -> bool + Send + 'static,
        hear: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Self {
        let slot = Arc::new(Slot::default());
        let shared = slot.clone();
        std::thread::spawn(move || {
            let mut give = give;
            if let Err(reason) = share(&shared, &mut give, Arc::new(hear)) {
                give(Err(reason));
            }
        });
        Self(slot)
    }
}

fn share(
    slot: &Arc<Slot>,
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
    hear: Arc<Hear>,
) -> Result<(), String> {
    let mut room = slot.state().room.take().unwrap_or(USUAL);
    loop {
        // Exists only while somebody looks at it.
        let extra = (room.2 == EXTRA).then(|| Extra::new(room)).transpose()?;
        let until = Instant::now() + PATIENCE;
        let display = loop {
            match display(room.2) {
                // One that was just added is missing from the list for a moment.
                Err(_) if extra.is_some() && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                found => break found?,
            }
        };
        // SAFETY: reads plain values.
        let (width, height) = unsafe { (display.width() as f64, display.height() as f64) };
        let stream = Stream::start(&display, fit(width, height, DENSE, room), slot, &hear)?;
        let mut resize = |room| stream.resize(fit(width, height, DENSE, room));
        let next = pump(slot, room.2, WHOLE, &mut resize, give)?;
        drop((stream, extra));
        let Some(next) = next else { return Ok(()) };
        room = next;
        // It shows the display from before.
        slot.change(|state| state.picture = None);
    }
}

/// Encodes what arrives until sharing stops or nobody watches, or until the viewer wants another
/// display. At least every `whole` pictures is one that needs none before it.
pub(crate) fn pump(
    slot: &Slot,
    display: u8,
    whole: i32,
    resize: &mut dyn FnMut(Room),
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
) -> Result<Option<Room>, String> {
    let mut encoder: Option<Encoder> = None;
    let mut last = None;
    let mut again = 0;
    let mut share = 1.;
    loop {
        match slot.next((again > 0).then_some(PAUSE))? {
            Next::Picture(picture) => {
                last = Some(picture);
                again = AGAIN;
            }
            Next::Room(room) if room.2 != display => return Ok(Some(room)),
            Next::Room(room) => {
                resize(room);
                continue;
            }
            Next::Share(new) => {
                share = new;
                if let Some(encoder) = &encoder {
                    encoder.set_share(share)?;
                }
                continue;
            }
            Next::Same => again -= 1,
            Next::Stop => return Ok(None),
        }
        let Some(picture) = &last else { continue };
        // Pictures of the new size come a little after it was asked for.
        let size = (
            CVPixelBufferGetWidth(&picture.0) as i32,
            CVPixelBufferGetHeight(&picture.0) as i32,
        );
        let encoder = match &mut encoder {
            Some(encoder) if encoder.size == size => encoder,
            old => {
                let encoder = old.insert(Encoder::new(size.0, size.1, whole)?);
                encoder.set_share(share)?;
                encoder
            }
        };
        if let Some(frame) = encoder.encode(&picture.0)? {
            if !give(Ok(frame)) {
                return Ok(None);
            }
        }
    }
}

/// The main one if there is none with that number.
fn display(number: u8) -> Result<Retained<SCDisplay>, String> {
    let (tell, told) = mpsc::channel();
    let found = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: macOS passes a valid object or null in each place.
            let result = match (unsafe { content.as_ref() }, unsafe { error.as_ref() }) {
                (Some(content), _) => {
                    let wanted = numbered(number);
                    // SAFETY: reads properties of valid objects.
                    let displays = unsafe { content.displays() };
                    let display = displays
                        .iter()
                        .find(|display| Some(unsafe { display.displayID() }) == wanted);
                    display.ok_or_else(|| "no display is on".to_owned())
                }
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Err("macOS did not list the displays".into()),
            };
            let _ = tell.send(result);
        },
    );
    // SAFETY: the block has the right type and is kept by macOS for as long as it needs it.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&found) };
    told.recv_timeout(PATIENCE)
        .map_err(|_| "macOS did not list the displays".to_owned())?
}

struct Stream(
    Retained<SCStream>,
    Retained<SCStreamConfiguration>,
    #[allow(dead_code)] Retained<Output>,
);
impl Stream {
    fn start(
        display: &SCDisplay,
        (width, height): (i32, i32),
        slot: &Arc<Slot>,
        hear: &Arc<Hear>,
    ) -> Result<Self, String> {
        let output = Output::alloc().set_ivars((slot.clone(), hear.clone()));
        // SAFETY: init of NSObject.
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        // SAFETY: valid objects and plain values throughout.
        let (stream, settings) = unsafe {
            let filter = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                display,
                &NSArray::<SCWindow>::new(),
            );
            let settings = SCStreamConfiguration::new();
            settings.setWidth(width as usize);
            settings.setHeight(height as usize);
            settings.setMinimumFrameInterval(CMTime::new(1, RATE));
            settings.setPixelFormat(NV12);
            // What a decoder takes for granted. The colours of a Mac display are wider.
            settings.setColorSpaceName(kCGColorSpaceSRGB);
            settings.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
            // The viewer shows its own pointer, which is never late.
            settings.setShowsCursor(false);
            // One waits, one is kept to be sent again, and the rest is for macOS to fill.
            settings.setQueueDepth(6);
            settings.setCapturesAudio(true);
            settings.setSampleRate(RATE_OF_SOUND as isize);
            settings.setChannelCount(2);
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &settings,
                Some(ProtocolObject::from_ref(&*output)),
            );
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                    Some(&DispatchQueue::new("org.nexus.screen", None)),
                )
                .map_err(|error| error.localizedDescription().to_string())?;
            // Without it the screen is still worth showing.
            let _ = stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*output),
                SCStreamOutputType::Audio,
                Some(&DispatchQueue::new("org.nexus.sound", None)),
            );
            (stream, settings)
        };
        let stream = Self(stream, settings, output);
        let (tell, told) = mpsc::channel();
        let started = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: macOS passes a valid object or null.
            let error = unsafe { error.as_ref() };
            let _ = tell.send(error.map(|error| error.localizedDescription().to_string()));
        });
        // SAFETY: as for the displays above.
        unsafe { stream.0.startCaptureWithCompletionHandler(Some(&started)) };
        match told.recv_timeout(PATIENCE) {
            Ok(None) => Ok(stream),
            Ok(Some(reason)) => Err(reason),
            Err(_) => Err("macOS did not start showing the screen".into()),
        }
    }

    /// If this fails, the pictures keep their size and the viewer scales them.
    fn resize(&self, (width, height): (i32, i32)) {
        // SAFETY: valid objects and plain values.
        unsafe {
            self.1.setWidth(width as usize);
            self.1.setHeight(height as usize);
            self.0.updateConfiguration_completionHandler(&self.1, None);
        }
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: a stream that is not running only reports an error, to nobody.
        unsafe { self.0.stopCaptureWithCompletionHandler(None) };
    }
}

/// Absent for silence, and for what is not in the form that was asked for.
fn sound_of(sample: &CMSampleBuffer) -> Option<Vec<u8>> {
    // SAFETY: the sample is valid, its description lives as long as it does, and the buffer is as
    // large as the data.
    unsafe {
        let format = sample.format_description()?;
        let about = CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref()?;
        let floats = about.mFormatFlags & kAudioFormatFlagIsFloat != 0;
        if !floats || about.mBitsPerChannel != 32 || about.mChannelsPerFrame != 2 {
            return None;
        }
        let block = sample.data_buffer()?;
        let mut data = vec![0u8; block.data_length()];
        let to = NonNull::new(data.as_mut_ptr())?;
        if data.is_empty() || block.copy_data_bytes(0, data.len(), to.cast()) != 0 {
            return None;
        }
        let apart = about.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
        from_floats(&data, apart)
    }
}

type Encoded = Result<Frame, String>;

struct Encoder {
    size: (i32, i32),
    session: CFRetained<VTCompressionSession>,
    begun: Instant,
    /// When the last picture was encoded, in milliseconds.
    time: i64,
    /// Boxed, because the encoder keeps its address.
    tell: *mut mpsc::Sender<Encoded>,
    done: mpsc::Receiver<Encoded>,
}

unsafe extern "C-unwind" fn encoded(
    tell: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: the sender that `Encoder` keeps until the session is over.
    let tell = unsafe { &*tell.cast::<mpsc::Sender<Encoded>>() };
    // SAFETY: valid or null. It is null for a picture that the encoder left out.
    let result = match unsafe { sample.as_ref() } {
        _ if status != 0 => Err(format!("the video encoder failed ({status})")),
        None => return,
        Some(sample) => frame_of(sample),
    };
    let _ = tell.send(result);
}

impl Encoder {
    fn new(width: i32, height: i32, whole: i32) -> Result<Self, String> {
        // SAFETY: constants of the frameworks.
        let (low_latency, yes, no) = unsafe {
            (
                kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
                kCFBooleanTrue.ok_or("no booleans")?,
                kCFBooleanFalse.ok_or("no booleans")?,
            )
        };
        // Otherwise decoders hold several frames back, in case they come out of order.
        let wishes = CFDictionary::from_slices(&[low_latency], &[yes]);
        let (tell, done) = mpsc::channel();
        let tell = Box::into_raw(Box::new(tell));
        let mut session = null_mut();
        // SAFETY: `encoded` fits, and `tell` lives until the session is over.
        let status = unsafe {
            VTCompressionSession::create(
                None,
                width,
                height,
                H264,
                Some(wishes.as_opaque()),
                None,
                None,
                Some(encoded),
                tell.cast(),
                NonNull::from(&mut session),
            )
        };
        let Some(session) = NonNull::new(session).filter(|_| status == 0) else {
            // SAFETY: made above, and no session refers to it.
            drop(unsafe { Box::from_raw(tell) });
            return Err(format!("this Mac has no video encoder ready ({status})"));
        };
        let encoder = Self {
            size: (width, height),
            // SAFETY: the session was created for us.
            session: unsafe { CFRetained::from_raw(session) },
            begun: Instant::now(),
            time: -1,
            tell,
            done,
        };
        // SAFETY: constants of the framework, and values of the types it documents.
        unsafe {
            encoder.set(kVTCompressionPropertyKey_RealTime, yes)?;
            encoder.set(kVTCompressionPropertyKey_AllowFrameReordering, no)?;
            let profile = kVTProfileLevel_H264_High_AutoLevel;
            encoder.set(kVTCompressionPropertyKey_ProfileLevel, profile)?;
            // Without them a decoder guesses by the size.
            encoder.set(
                kVTCompressionPropertyKey_ColorPrimaries,
                kCVImageBufferColorPrimaries_ITU_R_709_2,
            )?;
            encoder.set(
                kVTCompressionPropertyKey_TransferFunction,
                kCVImageBufferTransferFunction_ITU_R_709_2,
            )?;
            encoder.set(
                kVTCompressionPropertyKey_YCbCrMatrix,
                kCVImageBufferYCbCrMatrix_ITU_R_709_2,
            )?;
            for (key, value) in [
                (
                    kVTCompressionPropertyKey_AverageBitRate,
                    bits((width, height), 1.) as i32,
                ),
                (kVTCompressionPropertyKey_ExpectedFrameRate, RATE),
                (kVTCompressionPropertyKey_MaxKeyFrameInterval, whole),
            ] {
                encoder.set(key, &CFNumber::new_i32(value))?;
            }
        }
        Ok(encoder)
    }

    fn set_share(&self, share: f32) -> Result<(), String> {
        let bits = CFNumber::new_i32(bits(self.size, share) as i32);
        // SAFETY: a constant of the framework.
        self.set(unsafe { kVTCompressionPropertyKey_AverageBitRate }, &bits)
    }

    fn set(&self, key: &CFString, value: &CFType) -> Result<(), String> {
        // SAFETY: a compression session is a session, and the caller passes a fitting value.
        let status = unsafe { VTSessionSetProperty(&self.session, key, Some(value)) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!("the video encoder refused {key} ({status})"))
        }
    }

    /// Absent when the encoder left the picture out.
    fn encode(&mut self, picture: &CVPixelBuffer) -> Result<Option<Frame>, String> {
        // The true time. Otherwise a picture after a rest gets no more data than one in motion.
        let now = self.begun.elapsed().as_millis() as i64;
        self.time = now.max(self.time + 1);
        // SAFETY: valid objects. Finishing at once keeps the video from running behind.
        let status = unsafe {
            let time = CMTime::new(self.time, 1000);
            match self.session.encode_frame(
                picture,
                time,
                kCMTimeInvalid,
                None,
                null_mut(),
                null_mut(),
            ) {
                0 => self.session.complete_frames(kCMTimeInvalid),
                failed => failed,
            }
        };
        if status != 0 {
            return Err(format!("the video encoder failed ({status})"));
        }
        self.done.try_recv().ok().transpose()
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: after this the encoder calls nothing any more, so the sender can go.
        unsafe {
            self.session.invalidate();
            drop(Box::from_raw(self.tell));
        }
    }
}

fn frame_of(sample: &CMSampleBuffer) -> Encoded {
    let broken = || "the video encoder gave an empty frame".to_owned();
    // SAFETY: the sample is valid, and the buffer is as large as the data.
    let data = unsafe {
        let block = sample.data_buffer().ok_or_else(broken)?;
        let mut data = vec![0u8; block.data_length()];
        let to = NonNull::new(data.as_mut_ptr()).ok_or_else(broken)?;
        if data.is_empty() || block.copy_data_bytes(0, data.len(), to.cast()) != 0 {
            return Err(broken());
        }
        data
    };
    let (key, units) = with_start_codes(&data).ok_or_else(broken)?;
    let mut data = Vec::new();
    if key {
        // SAFETY: as above.
        let format = unsafe { sample.format_description() }.ok_or_else(broken)?;
        for index in 0..2 {
            data.extend(START);
            data.extend(parameter_set(&format, index).ok_or_else(broken)?);
        }
    }
    data.extend(units);
    Ok(Frame { key, data })
}

/// Puts a start code where the encoder wrote the length of each unit, as decoders expect it
/// without a description of the video. Also tells whether the picture stands on its own.
fn with_start_codes(mut data: &[u8]) -> Option<(bool, Vec<u8>)> {
    let mut key = false;
    let mut units = Vec::with_capacity(data.len());
    while !data.is_empty() {
        let (size, rest) = data.split_first_chunk::<4>()?;
        let (unit, rest) = rest.split_at_checked(u32::from_be_bytes(*size) as usize)?;
        key |= unit.first()? & 0x1F == 5;
        units.extend(START);
        units.extend(unit);
        data = rest;
    }
    Some((key, units))
}

/// What a decoder has to know before the first picture.
fn parameter_set(format: &CMFormatDescription, index: usize) -> Option<Vec<u8>> {
    let (mut start, mut size) = (std::ptr::null(), 0);
    // SAFETY: both places are valid to write, and the result belongs to `format`.
    unsafe {
        let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            format,
            index,
            &mut start,
            &mut size,
            null_mut(),
            null_mut(),
        );
        (status == 0 && !start.is_null()).then(|| std::slice::from_raw_parts(start, size).to_vec())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! These encode drawn pictures. The screen is never looked at.
    use super::*;
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress,
    };

    /// Grey, with a white bar at `x`.
    pub(crate) fn drawn(width: usize, height: usize, x: usize) -> CFRetained<CVPixelBuffer> {
        let mut picture = null_mut();
        unsafe {
            let made =
                CVPixelBufferCreate(None, width, height, NV12, None, NonNull::from(&mut picture));
            assert_eq!(made, 0);
            let picture = CFRetained::from_raw(NonNull::new(picture).unwrap());
            CVPixelBufferLockBaseAddress(&picture, CVPixelBufferLockFlags(0));
            for (plane, rows) in [(0, height), (1, height / 2)] {
                let start = CVPixelBufferGetBaseAddressOfPlane(&picture, plane).cast::<u8>();
                let length = CVPixelBufferGetBytesPerRowOfPlane(&picture, plane);
                let all = std::slice::from_raw_parts_mut(start, length * rows);
                all.fill(128);
                for row in all.chunks_mut(length).filter(|_| plane == 0) {
                    row[x..x + 40].fill(235);
                }
            }
            CVPixelBufferUnlockBaseAddress(&picture, CVPixelBufferLockFlags(0));
            picture
        }
    }

    /// Video of pictures with the bar at these places. A build server may have no encoder.
    pub(crate) fn video((width, height): (usize, usize), bars: &[usize]) -> Option<Vec<Frame>> {
        let mut encoder = Encoder::new(width as i32, height as i32, WHOLE).ok()?;
        let mut frame = |x: &usize| encoder.encode(&drawn(width, height, *x)).unwrap();
        bars.iter().map(&mut frame).collect()
    }

    #[test]
    fn pictures_become_video_at_once() {
        // A build server may have no encoder.
        let Ok(mut encoder) = Encoder::new(640, 400, WHOLE) else {
            return;
        };
        let mut video = Vec::new();
        for index in 0..30 {
            let frame = encoder.encode(&drawn(640, 400, index * 20)).unwrap();
            let frame = frame.expect("every picture gives a frame");
            assert_eq!(frame.key, index == 0);
            assert_eq!(frame.data[..4], START);
            // The first one brings what a decoder needs to begin.
            assert_eq!(frame.data[4] & 0x1F == 7, frame.key);
            video.push(frame);
        }
        // To try it in a decoder: NEXUS_VIDEO=/file cargo test video
        if let Ok(path) = std::env::var("NEXUS_VIDEO") {
            let mut all = Vec::new();
            for frame in video {
                all.extend((frame.data.len() as u32).to_be_bytes());
                all.push(frame.key.into());
                all.extend(frame.data);
            }
            std::fs::write(path, all).unwrap();
        }
    }

    #[test]
    fn the_last_picture_is_sent_again_until_it_is_settled() {
        if Encoder::new(640, 400, WHOLE).is_err() {
            return;
        }
        let slot = Arc::new(Slot::default());
        slot.change(|state| state.picture = Some(Picture(drawn(640, 400, 0))));
        let (tell, told) = mpsc::channel();
        let shared = slot.clone();
        let pumping = std::thread::spawn(move || {
            pump(&shared, 0, WHOLE, &mut |_| {}, &mut |frame| {
                tell.send(frame).is_ok()
            })
        });
        for _ in 0..=AGAIN {
            told.recv_timeout(PATIENCE).unwrap().unwrap();
        }
        // Then a screen at rest costs nothing.
        assert!(told.recv_timeout(PAUSE * 5).is_err());
        slot.change(|state| state.stop = true);
        assert_eq!(pumping.join().unwrap(), Ok(None));

        // Another size only changes the pictures. Another display takes another stream.
        slot.change(|state| {
            state.stop = false;
            state.room = Some((800, 600, 1));
        });
        let mut sizes = 0;
        let ended = pump(&slot, 0, WHOLE, &mut |_| sizes += 1, &mut |_| true);
        assert_eq!((ended, sizes), (Ok(Some((800, 600, 1))), 0));
    }

    #[test]
    fn a_slow_network_gets_less_data_at_once() {
        let Ok(mut encoder) = Encoder::new(1280, 800, WHOLE) else {
            return;
        };
        // Noise, which takes all the data it can get.
        let mut seed = 1u32;
        let mut second = |encoder: &mut Encoder| {
            let mut size = 0;
            for _ in 0..60 {
                let picture = drawn(1280, 800, 0);
                unsafe {
                    CVPixelBufferLockBaseAddress(&picture, CVPixelBufferLockFlags(0));
                    let start = CVPixelBufferGetBaseAddressOfPlane(&picture, 0).cast::<u8>();
                    let length = CVPixelBufferGetBytesPerRowOfPlane(&picture, 0) * 800;
                    for byte in std::slice::from_raw_parts_mut(start, length) {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        *byte = 100 + (seed >> 27) as u8;
                    }
                    CVPixelBufferUnlockBaseAddress(&picture, CVPixelBufferLockFlags(0));
                }
                let frame = encoder.encode(&picture).unwrap();
                size += frame.map_or(0, |frame| frame.data.len());
                std::thread::sleep(Duration::from_millis(8));
            }
            size
        };
        second(&mut encoder);
        let usual = second(&mut encoder);
        encoder.set_share(0.2).unwrap();
        second(&mut encoder);
        let less = second(&mut encoder);
        assert!(less * 2 < usual, "{usual} {less}");
    }

    #[test]
    fn units_get_start_codes_and_broken_ones_are_refused() {
        let data = [0, 0, 0, 2, 0x06, 9, 0, 0, 0, 1, 0x65];
        let (key, units) = with_start_codes(&data).unwrap();
        assert!(key);
        assert_eq!(units, [0, 0, 0, 1, 0x06, 9, 0, 0, 0, 1, 0x65]);
        assert!(!with_start_codes(&[0, 0, 0, 1, 0x41]).unwrap().0);
        assert!(with_start_codes(&[0, 0, 0, 9, 0x41]).is_none());
        assert!(with_start_codes(&[0, 0]).is_none());
    }

    #[test]
    fn only_the_newest_picture_waits_and_stopping_wakes() {
        let slot = Arc::new(Slot::default());
        for x in [0, 100] {
            slot.change(|state| state.picture = Some(Picture(drawn(640, 400, x))));
        }
        assert!(matches!(slot.next(None), Ok(Next::Picture(_))));
        assert!(slot.state().picture.is_none());
        assert!(matches!(slot.next(Some(PAUSE)), Ok(Next::Same)));
        let share = ScreenShare(slot.clone());
        let waiting = std::thread::spawn(move || matches!(slot.next(None), Ok(Next::Stop)));
        drop(share);
        assert!(waiting.join().unwrap());
    }
}
