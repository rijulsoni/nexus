//! The microphone of this PC, and playing what one of another computer hears: over the speakers,
//! or into a virtual cable that other programs take for a microphone. The user installs that.
use crate::{
    sound::{Waiting, RATE},
    win_screen::Media,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::sleep,
    time::Duration,
};
use windows::{
    core::{Error, Result as Done, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::Com::{
            CoCreateInstance, CoTaskMemFree, StructuredStorage::PropVariantToStringAlloc,
            CLSCTX_ALL, STGM_READ,
        },
    },
};

/// Where programs play into the cable, and the microphone that it then is.
const CABLE: &str = "CABLE Input";
const CABLE_MIC: &str = "CABLE Output";
const NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
const PACE: Duration = Duration::from_millis(5);
const AGAIN: Duration = Duration::from_secs(1);
/// How much Windows keeps for us, in units of 100 nanoseconds.
const KEPT: i64 = 2_000_000;
/// How much of that is filled, a fiftieth of a second.
const FILLED: u32 = RATE / 50;
const FORM: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: 1,
    nChannels: 1,
    nSamplesPerSec: RATE,
    nAvgBytesPerSec: RATE * 2,
    nBlockAlign: 2,
    wBitsPerSample: 16,
    cbSize: 0,
};

const DENIED: HRESULT = HRESULT(0x8007_0005_u32 as i32);
fn why(error: Error) -> String {
    match error.code() {
        DENIED => "Windows blocks microphones. Turn on microphone access in Settings › Privacy & \
            security › Microphone"
            .into(),
        AUDCLNT_E_DEVICE_IN_USE => "another program has the microphone for itself".into(),
        AUDCLNT_E_DEVICE_INVALIDATED => "the microphone was unplugged".into(),
        _ => format!("the microphone does not work ({error})"),
    }
}

struct Device {
    device: IMMDevice,
    id: String,
    name: String,
}
fn all() -> Done<IMMDeviceEnumerator> {
    // SAFETY: the class makes such objects.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn about(device: IMMDevice) -> Done<Device> {
    // SAFETY: valid objects, and texts that are copied and then freed once.
    unsafe {
        let text = |text: windows::core::PWSTR| {
            let copy = String::from_utf16_lossy(text.as_wide());
            CoTaskMemFree(Some(text.0.cast()));
            copy
        };
        let id = text(device.GetId()?);
        let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&NAME)?;
        let name = text(PropVariantToStringAlloc(&name)?);
        Ok(Device { device, id, name })
    }
}
/// Those that are plugged in: speakers with `eRender`, microphones with `eCapture`.
fn devices(way: EDataFlow) -> Done<Vec<Device>> {
    // SAFETY: valid objects.
    unsafe {
        let list = all()?.EnumAudioEndpoints(way, DEVICE_STATE_ACTIVE)?;
        let found = (0..list.GetCount()?).filter_map(|index| about(list.Item(index).ok()?).ok());
        Ok(found.collect())
    }
}

/// The virtual cable, if there is one: what Windows calls it, and the microphone to choose in
/// other programs.
pub fn cable() -> Option<(String, String)> {
    // On a thread of its own, because the caller may have set up Windows in another way.
    let find = || {
        let _media = Media::start().ok()?;
        let mut all = devices(eRender).ok()?.into_iter();
        let cable = all.find(|device| device.name.starts_with(CABLE))?;
        Some((cable.id, CABLE_MIC.to_owned()))
    };
    std::thread::spawn(find).join().ok()?
}

/// All but the cable, the usual one first.
fn real() -> Done<Vec<Device>> {
    // SAFETY: valid objects.
    let usual = unsafe { all()?.GetDefaultAudioEndpoint(eCapture, eConsole) };
    let usual = usual.and_then(about).map(|usual| usual.id).ok();
    let mut found = devices(eCapture)?;
    // The cable often becomes the usual one when it is installed. It would send back what comes
    // from the other side.
    found.retain(|device| !device.name.starts_with(CABLE_MIC));
    found.sort_by_key(|device| usual.as_ref() != Some(&device.id));
    Ok(found)
}
/// What Windows calls the microphones to choose from, and their names, the usual one first. Turns
/// none on. Needs a thread that nothing else has set up.
pub fn mics() -> Vec<(String, String)> {
    let list = Media::start().and_then(|_media| real());
    let named = |device: Device| (device.id, device.name);
    list.unwrap_or_default().into_iter().map(named).collect()
}
fn microphone(wanted: Option<&str>) -> Done<IMMDevice> {
    let mut all = real()?.into_iter();
    let found = all.find(|device| wanted.is_none_or(|id| device.id == id));
    let missing = if wanted.is_some() {
        AUDCLNT_E_DEVICE_INVALIDATED
    } else {
        MISSING
    };
    found
        .map(|found| found.device)
        .ok_or_else(|| Error::from(missing))
}
/// What Windows says when there is no such device.
const MISSING: HRESULT = HRESULT(0x8007_0490_u32 as i32);

/// The microphone is on until this is dropped.
pub struct MicShare(Arc<AtomicBool>);
impl Drop for MicShare {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
impl MicShare {
    /// Turns on the microphone that `mics` calls so, or the usual one. `give` gets what it hears,
    /// or the reason why that ended. It must not wait.
    pub fn start(
        wanted: Option<&str>,
        give: impl Fn(Result<Vec<u8>, String>) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        let wanted = wanted.map(str::to_owned);
        std::thread::spawn(move || {
            let result = Media::start().and_then(|_media| listen(wanted.as_deref(), &ended, &give));
            if let Err(error) = result {
                give(Err(if error.code() == MISSING {
                    "this PC has no microphone".into()
                } else {
                    why(error)
                }));
            }
        });
        Ok(Self(stop))
    }
}

fn listen(
    wanted: Option<&str>,
    stop: &AtomicBool,
    give: &dyn Fn(Result<Vec<u8>, String>),
) -> Done<()> {
    let device = microphone(wanted)?;
    // SAFETY: valid objects. Windows converts to the form asked for, and the bytes of each piece
    // are only read until it is let go of.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, convert, KEPT, 0, &FORM, None)?;
        let pieces: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        while !stop.load(Ordering::SeqCst) {
            while pieces.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                pieces.GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                let size = count as usize * 2;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let sound = if silent || data.is_null() {
                    vec![0; size]
                } else {
                    std::slice::from_raw_parts(data, size).to_vec()
                };
                pieces.ReleaseBuffer(count)?;
                give(Ok(sound));
            }
            sleep(PACE);
        }
        client.Stop()
    }
}

/// Plays until dropped.
pub struct Player {
    stop: Arc<AtomicBool>,
    waiting: Arc<Mutex<Waiting>>,
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}
impl Player {
    /// Over the speakers, or into the `cable` that Windows calls so.
    pub fn start(cable: Option<&str>) -> Result<Self, String> {
        let player = Self {
            stop: Arc::default(),
            waiting: Arc::default(),
        };
        let (stop, waiting) = (player.stop.clone(), player.waiting.clone());
        let cable = cable.map(str::to_owned);
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            let _media = match Media::start() {
                Ok(media) => media,
                Err(error) => return drop(tell.send(Err(error))),
            };
            let mut tell = Some(tell);
            while !stop.load(Ordering::SeqCst) {
                let begun = &mut || {
                    if let Some(tell) = tell.take() {
                        let _ = tell.send(Ok(()));
                    }
                };
                let result = play(cable.as_deref(), &stop, &waiting, begun);
                if let (Err(error), Some(tell)) = (result, tell.take()) {
                    let _ = tell.send(Err(error));
                    return;
                }
                // The speakers were unplugged. Others may come.
                sleep(AGAIN);
            }
        });
        let begun = told.recv().unwrap_or_else(|_| Err(Error::empty()));
        begun.map_err(|error| format!("Windows cannot play it ({error})"))?;
        Ok(player)
    }
    pub fn add(&self, sound: &[u8]) {
        let waiting = self.waiting.lock();
        waiting
            .unwrap_or_else(|error| error.into_inner())
            .add(sound);
    }
}

fn play(
    cable: Option<&str>,
    stop: &AtomicBool,
    waiting: &Mutex<Waiting>,
    begun: &mut dyn FnMut(),
) -> Done<()> {
    // SAFETY: valid objects, a name that ends with zero, and as much room as Windows was asked
    // for.
    unsafe {
        let usual = || all()?.GetDefaultAudioEndpoint(eRender, eConsole);
        let device = match cable {
            Some(id) => {
                let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
                all()?.GetDevice(PCWSTR(id.as_ptr()))?
            }
            None => usual()?,
        };
        let name = about(device.clone())?.id;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, convert, KEPT, 0, &FORM, None)?;
        // Windows plays larger pieces than ours on some devices.
        let filled = FILLED.max(client.GetBufferSize()? / 4);
        let pieces: IAudioRenderClient = client.GetService()?;
        client.Start()?;
        begun();
        let mut rounds = 0u32;
        while !stop.load(Ordering::SeqCst) {
            let room = filled.saturating_sub(client.GetCurrentPadding()?);
            if room > 0 {
                let to = pieces.GetBuffer(room)?.cast::<i16>();
                let to = std::slice::from_raw_parts_mut(to, room as usize);
                let waiting = waiting.lock();
                waiting.unwrap_or_else(|error| error.into_inner()).fill(to);
                pieces.ReleaseBuffer(room, 0)?;
            }
            rounds += 1;
            // Whether the user chose other speakers.
            if cable.is_none() && rounds.is_multiple_of(200) && about(usual()?)?.id != name {
                break;
            }
            sleep(PACE);
        }
        client.Stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns no microphone on. What is played is silence.
    #[test]
    fn silence_is_played_and_unknown_cables_are_refused() {
        println!("cable: {:?}", cable());
        let all = std::thread::spawn(mics).join().unwrap();
        assert!(all
            .iter()
            .all(|(id, name)| !id.is_empty() && !name.starts_with(CABLE_MIC)));
        let (tell, told) = mpsc::channel();
        let _share = MicShare::start(Some("no such microphone"), move |heard| {
            let _ = tell.send(heard);
        });
        assert!(told.recv().unwrap().is_err());
        match Player::start(None) {
            Ok(player) => {
                player.add(&vec![0; RATE as usize / 5]);
                sleep(Duration::from_millis(300));
                assert!(player.waiting.lock().unwrap().len() < RATE as usize / 10);
            }
            Err(error) => eprintln!("no speakers here: {error}"),
        }
        assert!(Player::start(Some("no such cable")).is_err());
    }
}
