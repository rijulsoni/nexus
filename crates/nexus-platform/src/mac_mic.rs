//! The microphone of this Mac, and playing what one of another computer hears: over the speakers,
//! or into a virtual cable that other programs take for a microphone. The user installs that.
use crate::sound::{Waiting, RATE};
use dispatch2::DispatchQueue;
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    AnyThread, DefinedClass,
};
use objc2_av_foundation::{
    AVCaptureAudioDataOutput, AVCaptureAudioDataOutputSampleBufferDelegate, AVCaptureConnection,
    AVCaptureDevice, AVCaptureDeviceInput, AVCaptureOutput, AVCaptureSession, AVMediaTypeAudio,
};
use objc2_core_audio_types::{
    kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger,
    kAudioFormatLinearPCM, AudioStreamBasicDescription,
};
use objc2_core_media::{CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer};
use objc2_foundation::{NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString};
use std::{
    ffi::c_void,
    ptr::{null, null_mut, NonNull},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

const NONE: &str = "this Mac has no microphone";
const GONE: &str = "the microphone was unplugged";
const LOOK: Duration = Duration::from_millis(500);
/// The names of virtual cables that are known to work, as they begin.
const CABLES: [&str; 2] = ["BlackHole", "VB-Cable"];

type Tell = dyn Fn(Result<Vec<u8>, String>) + Send + Sync;

/// What macOS calls each of its microphones, and their names. A cable is among them.
fn microphones() -> Vec<(String, String)> {
    // SAFETY: a constant of the framework, and valid objects.
    unsafe {
        let Some(audio) = AVMediaTypeAudio else {
            return Vec::new();
        };
        // Its replacement wants a list of kinds, and leaves out those that it does not name.
        #[allow(deprecated)]
        let all = AVCaptureDevice::devicesWithMediaType(audio);
        let named = |device: Retained<AVCaptureDevice>| {
            (
                device.uniqueID().to_string(),
                device.localizedName().to_string(),
            )
        };
        all.iter().map(named).collect()
    }
}
fn is_cable(name: &str) -> bool {
    CABLES.iter().any(|cable| name.starts_with(cable))
}

/// The virtual cable, if there is one: what macOS calls it, and the microphone to choose in other
/// programs.
pub fn cable() -> Option<(String, String)> {
    microphones().into_iter().find(|(_, name)| is_cable(name))
}

/// The microphones to choose from, the usual one first. A cable is left out: it would send back
/// what comes from the other side. Turns none on.
pub fn mics() -> Vec<(String, String)> {
    // SAFETY: a constant of the framework, and valid objects.
    let usual = unsafe {
        AVMediaTypeAudio
            .and_then(|audio| AVCaptureDevice::defaultDeviceWithMediaType(audio))
            .map(|device| device.uniqueID().to_string())
    };
    let mut all = microphones();
    all.retain(|(_, name)| !is_cable(name));
    all.sort_by_key(|(id, _)| usual.as_ref() != Some(id));
    all
}
fn device(id: &str) -> Option<Retained<AVCaptureDevice>> {
    // SAFETY: a valid text.
    unsafe { AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)) }
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "NexusMicrophoneOutput"]
    #[ivars = Arc<Tell>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for Output {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn output(&self, _: &AVCaptureOutput, sample: &CMSampleBuffer, _: &AVCaptureConnection) {
            if let Some(sound) = sound_of(sample) {
                self.ivars()(Ok(sound));
            }
        }
    }
);

/// Absent for what is not in the form that was asked for.
fn sound_of(sample: &CMSampleBuffer) -> Option<Vec<u8>> {
    // SAFETY: the sample is valid, its description lives as long as it does, and the buffer is as
    // large as the data.
    unsafe {
        let format = sample.format_description()?;
        let about = CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref()?;
        let floats = about.mFormatFlags & kAudioFormatFlagIsFloat != 0;
        if floats || about.mBitsPerChannel != 16 || about.mChannelsPerFrame != 1 {
            return None;
        }
        let block = sample.data_buffer()?;
        let mut data = vec![0u8; block.data_length()];
        let to = NonNull::new(data.as_mut_ptr())?;
        (!data.is_empty() && block.copy_data_bytes(0, data.len(), to.cast()) == 0).then_some(data)
    }
}

#[link(name = "AVFAudio", kind = "framework")]
unsafe extern "C" {
    static AVFormatIDKey: &'static NSString;
    static AVSampleRateKey: &'static NSString;
    static AVNumberOfChannelsKey: &'static NSString;
    static AVLinearPCMBitDepthKey: &'static NSString;
    static AVLinearPCMIsFloatKey: &'static NSString;
    static AVLinearPCMIsBigEndianKey: &'static NSString;
    static AVLinearPCMIsNonInterleaved: &'static NSString;
}

/// One value of two bytes 48,000 times a second, the low byte first.
fn form() -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: constants of the framework.
    let keys = unsafe {
        [
            AVFormatIDKey,
            AVSampleRateKey,
            AVNumberOfChannelsKey,
            AVLinearPCMBitDepthKey,
            AVLinearPCMIsFloatKey,
            AVLinearPCMIsBigEndianKey,
            AVLinearPCMIsNonInterleaved,
        ]
    };
    let values = [kAudioFormatLinearPCM, RATE, 1, 16, 0, 0, 0].map(NSNumber::new_u32);
    let values = values.each_ref().map(|value| -> &AnyObject { value });
    NSDictionary::from_slices(&keys, &values)
}

/// The microphone is on until this is dropped.
pub struct MicShare {
    session: Retained<AVCaptureSession>,
    _output: Retained<Output>,
    stop: Arc<AtomicBool>,
}
// SAFETY: a session may be used from any thread, and nothing uses the output but the session.
unsafe impl Send for MicShare {}
impl MicShare {
    /// Turns on the microphone that `mics` calls so, or the usual one. `give` gets what it hears,
    /// or the reason why that ended. It must not wait.
    pub fn start(
        wanted: Option<&str>,
        give: impl Fn(Result<Vec<u8>, String>) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let id = match wanted {
            Some(id) => id.to_owned(),
            None => mics().into_iter().next().ok_or(NONE)?.0,
        };
        let device = device(&id).ok_or(GONE)?;
        let give: Arc<Tell> = Arc::new(give);
        let output = Output::alloc().set_ivars(give.clone());
        // SAFETY: init of NSObject.
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        // SAFETY: valid objects and constants of the frameworks throughout, and each part is
        // only added after the session said that it can take it.
        unsafe {
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|error| error.localizedDescription().to_string())?;
            let sounds = AVCaptureAudioDataOutput::new();
            sounds.setAudioSettings(Some(&form()));
            sounds.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*output)),
                Some(&DispatchQueue::new("org.nexus.microphone", None)),
            );
            let session = AVCaptureSession::new();
            if !session.canAddInput(&input) || !session.canAddOutput(&sounds) {
                return Err("the microphone is not ready".into());
            }
            session.addInput(&input);
            session.addOutput(&sounds);
            session.startRunning();
            let stop = Arc::new(AtomicBool::new(false));
            let share = Self {
                session,
                _output: output,
                stop: stop.clone(),
            };
            // An unplugged microphone only goes quiet.
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if !crate::mac_mic::device(&id).is_some_and(|device| device.isConnected()) {
                        return give(Err(GONE.into()));
                    }
                    std::thread::sleep(LOOK);
                }
            });
            Ok(share)
        }
    }
}
impl Drop for MicShare {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // SAFETY: a valid object.
        unsafe { self.session.stopRunning() };
    }
}

#[repr(C)]
struct Buffer {
    room: u32,
    data: *mut c_void,
    size: u32,
    // More follows that is not used here.
}
type Queue = *mut c_void;
type Fill = unsafe extern "C" fn(*mut c_void, Queue, *mut Buffer);
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(
        format: *const AudioStreamBasicDescription,
        fill: Fill,
        with: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, room: u32, buffer: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut Buffer,
        count: u32,
        packets: *const c_void,
    ) -> i32;
    fn AudioQueueSetProperty(queue: Queue, key: u32, value: *const c_void, size: u32) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const c_void) -> i32;
    fn AudioQueueDispose(queue: Queue, now: u8) -> i32;
}
const DEVICE: u32 = u32::from_be_bytes(*b"aqcd");
/// A hundredth of a second at a time, and so many of them ahead.
const PIECE: usize = RATE as usize / 100;
const PIECES: usize = 3;

/// macOS calls this from a thread of its own whenever it has played a buffer.
unsafe extern "C" fn fill(waiting: *mut c_void, queue: Queue, buffer: *mut Buffer) {
    // SAFETY: `waiting` lives until the queue is gone, and the buffer has room for a piece.
    unsafe {
        let waiting = &*waiting.cast::<Mutex<Waiting>>();
        let to = std::slice::from_raw_parts_mut((*buffer).data.cast::<i16>(), PIECE);
        let mut waiting = waiting.lock().unwrap_or_else(|error| error.into_inner());
        waiting.fill(to);
        drop(waiting);
        (*buffer).size = (PIECE * 2) as u32;
        AudioQueueEnqueueBuffer(queue, buffer, 0, null());
    }
}

/// Plays until dropped.
pub struct Player {
    queue: Queue,
    waiting: Arc<Mutex<Waiting>>,
}
// SAFETY: a queue may be used from any thread.
unsafe impl Send for Player {}
impl Player {
    /// Over the speakers, or into the `cable` that macOS calls so.
    pub fn start(cable: Option<&str>) -> Result<Self, String> {
        let format = AudioStreamBasicDescription {
            mSampleRate: RATE.into(),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 2,
            mFramesPerPacket: 1,
            mBytesPerFrame: 2,
            mChannelsPerFrame: 1,
            mBitsPerChannel: 16,
            mReserved: 0,
        };
        let mut player = Self {
            queue: null_mut(),
            waiting: Arc::default(),
        };
        let worked = |code: i32| match code {
            0 => Ok(()),
            code => Err(format!("macOS cannot play it ({code})")),
        };
        // SAFETY: valid places, and a queue that `player` lets go of however this ends. The
        // buffers belong to the queue.
        unsafe {
            let with = Arc::as_ptr(&player.waiting).cast_mut().cast();
            worked(AudioQueueNewOutput(
                &format,
                fill,
                with,
                null(),
                null(),
                0,
                &mut player.queue,
            ))?;
            if let Some(cable) = cable {
                let name = NSString::from_str(cable);
                let name: *const NSString = &*name;
                let size = size_of::<*const NSString>() as u32;
                worked(AudioQueueSetProperty(
                    player.queue,
                    DEVICE,
                    (&raw const name).cast(),
                    size,
                ))?;
            }
            for _ in 0..PIECES {
                let mut buffer = null_mut();
                let room = (PIECE * 2) as u32;
                worked(AudioQueueAllocateBuffer(player.queue, room, &mut buffer))?;
                fill(with, player.queue, buffer);
            }
            worked(AudioQueueStart(player.queue, null()))?;
        }
        Ok(player)
    }
    pub fn add(&self, sound: &[u8]) {
        let waiting = self.waiting.lock();
        waiting
            .unwrap_or_else(|error| error.into_inner())
            .add(sound);
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        if !self.queue.is_null() {
            // SAFETY: a valid queue. Nothing is played or filled any more after this.
            unsafe { AudioQueueDispose(self.queue, 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns no microphone on. What is played is silence.
    #[test]
    fn silence_is_played_and_unknown_cables_are_refused() {
        for (id, name) in mics() {
            assert!(!is_cable(&name) && device(&id).is_some(), "{name}");
        }
        assert!(MicShare::start(Some("no such microphone"), |_| ()).is_err());
        // macOS would end the test here if it did not know this form.
        // SAFETY: valid objects.
        unsafe { AVCaptureAudioDataOutput::new().setAudioSettings(Some(&form())) };
        assert!(is_cable("BlackHole 2ch") && !is_cable("MacBook Pro Microphone"));
        match Player::start(None) {
            Ok(player) => {
                player.add(&vec![0; RATE as usize / 5]);
                std::thread::sleep(std::time::Duration::from_millis(200));
                // Less than was added, so macOS asks for it.
                assert!(player.waiting.lock().unwrap().len() < RATE as usize / 10);
            }
            Err(error) => eprintln!("no speakers here: {error}"),
        }
        assert!(Player::start(Some("no such cable")).is_err());
    }
}
