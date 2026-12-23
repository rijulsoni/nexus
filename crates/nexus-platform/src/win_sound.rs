//! What this PC plays, as programs hand it to the speakers. Windows calls this loopback.
use crate::{
    sound::{heard, RATE},
    win_screen::Media,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    core::{Result as Done, PWSTR},
    Win32::{
        Media::Audio::*,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL},
    },
};

const PACE: Duration = Duration::from_millis(10);
/// How often to look whether the user chose other speakers.
const LOOK: Duration = Duration::from_secs(1);
/// How much Windows keeps for us, in units of 100 nanoseconds.
const KEPT: i64 = 2_000_000;
const WAVE_PCM: u16 = 1;

/// Listens until dropped.
pub struct SoundShare(Arc<AtomicBool>);
impl Drop for SoundShare {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
impl SoundShare {
    /// `give` must not wait.
    pub fn start(give: impl Fn(Vec<u8>) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        std::thread::spawn(move || {
            let Ok(_media) = Media::start() else { return };
            while !ended.load(Ordering::SeqCst) {
                // Fails without speakers, and when they are unplugged. Others may come.
                let _ = listen(&ended, &give);
                sleep(LOOK);
            }
        });
        Self(stop)
    }
}

fn speakers() -> Done<(IMMDevice, Vec<u16>)> {
    // SAFETY: the class makes such objects, and the name is copied before it is freed.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let name: PWSTR = device.GetId()?;
        let copy = name.as_wide().to_vec();
        CoTaskMemFree(Some(name.0.cast()));
        Ok((device, copy))
    }
}

fn listen(stop: &AtomicBool, give: &dyn Fn(Vec<u8>)) -> Done<()> {
    let (device, name) = speakers()?;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_PCM,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    // SAFETY: valid objects. Windows converts to the format asked for, and the bytes of each
    // piece are only read until it is let go of.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            KEPT,
            0,
            &format,
            None,
        )?;
        let pieces: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut looked = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            while pieces.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                pieces.GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let sound = if silent || data.is_null() {
                    None
                } else {
                    let bytes = std::slice::from_raw_parts(data, count as usize * 4);
                    let (values, _) = bytes.as_chunks();
                    heard(values.iter().map(|two| i16::from_le_bytes(*two)))
                };
                pieces.ReleaseBuffer(count)?;
                if let Some(sound) = sound {
                    give(sound);
                }
            }
            if looked.elapsed() > LOOK {
                looked = Instant::now();
                if speakers()?.1 != name {
                    break;
                }
            }
            sleep(PACE);
        }
        client.Stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_when_told_with_or_without_speakers() {
        let _media = Media::start().unwrap();
        let stop = AtomicBool::new(true);
        if let Err(error) = listen(&stop, &|_| {}) {
            eprintln!("no speakers here: {error}");
        }
    }
}
