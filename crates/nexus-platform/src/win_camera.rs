//! Turns what a camera of this PC sees into H.264 video. Windows brings the pictures into one
//! form, whatever the camera gives, and its encoder in software makes the video.
use crate::{
    video::{form_for, packed},
    win_screen::{bytes, Encoder, Media},
};
use nexus_control::Frame;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface, Result as Done, GUID, HRESULT, PWSTR},
    Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree},
};
use windows_core::{implement, Ref};

const NONE: &str = "this PC has no camera";
/// The one that NEXUS itself offers to other programs here.
const OURS: &str = "NEXUS Camera";
/// How long a camera may take for a picture. Some need seconds for the first one.
const PATIENCE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(100);
/// A whole picture every two seconds, so that a viewer can begin at any time.
const WHOLE: u32 = 60;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

const DENIED: HRESULT = HRESULT(0x8007_0005_u32 as i32);
const BUSY: HRESULT = HRESULT(0x8007_00AA_u32 as i32);
fn why(error: Error) -> String {
    match error.code() {
        DENIED => "Windows blocks cameras. Turn on camera access in Settings › Privacy & \
            security › Camera"
            .into(),
        BUSY | MF_E_HW_MFT_FAILED_START_STREAMING | MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED => {
            "another program uses the camera".into()
        }
        MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED => "the camera was unplugged".into(),
        _ => format!("the camera does not work ({error})"),
    }
}

/// The cameras of this PC, each with what Windows calls it and its name. Turns none on.
pub fn cameras() -> Vec<(String, String)> {
    let list = Media::start().and_then(|_media| {
        let found = devices()?.into_iter();
        Ok(found.map(|(id, name, _)| (id, name)).collect())
    });
    list.unwrap_or_default()
}

fn devices() -> Done<Vec<(String, String, IMFActivate)>> {
    let text = |device: &IMFActivate, key: &GUID| {
        let (mut text, mut length) = (PWSTR::null(), 0);
        // SAFETY: Windows makes a text that is copied and then freed once.
        unsafe {
            device.GetAllocatedString(key, &mut text, &mut length)?;
            let copy = String::from_utf16_lossy(text.as_wide());
            CoTaskMemFree(Some(text.0.cast()));
            Done::Ok(copy)
        }
    };
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: Windows makes a list of `count`, whose parts are taken over once before it is freed.
    let all: Vec<IMFActivate> = unsafe {
        let mut wanted = None;
        MFCreateAttributes(&mut wanted, 1)?;
        let wanted = wanted.ok_or_else(Error::empty)?;
        wanted.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        MFEnumDeviceSources(&wanted, &mut list, &mut count)?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let all = (0..count as usize).filter_map(|index| list.add(index).read());
        let all = all.collect();
        CoTaskMemFree(Some(list.cast()));
        all
    };
    let known = all.into_iter().filter_map(|device| {
        let id = text(
            &device,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
        );
        let name = text(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
        Some((id.ok()?, name.ok()?, device))
    });
    Ok(known
        .filter(|(_, name, _)| !name.starts_with(OURS))
        .collect())
}

/// The camera is on until this is dropped.
pub struct CameraShare(Arc<AtomicBool>);
impl Drop for CameraShare {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
impl CameraShare {
    /// Turns on the camera with that name from `cameras`, or the first one. `give` gets every
    /// frame, or the reason why there are no more. It may wait, and returns false once nobody is
    /// watching.
    pub fn start(
        id: Option<String>,
        give: impl FnMut(Result<Frame, String>) -> bool + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let mut give = give;
            if let Err(reason) = share(id.as_deref(), &stopped, &mut give) {
                give(Err(reason));
            }
        });
        Self(stop)
    }
}

fn share(
    id: Option<&str>,
    stop: &AtomicBool,
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
) -> Result<(), String> {
    let _media = Media::start().map_err(why)?;
    let camera = Camera::open(id)?;
    film(&mut Reader::new(&camera.source).map_err(why)?, stop, give)
}

struct Camera {
    device: IMFActivate,
    source: IMFMediaSource,
}
impl Camera {
    fn open(id: Option<&str>) -> Result<Self, String> {
        let all = devices().map_err(why)?;
        if all.is_empty() {
            return Err(NONE.into());
        }
        let mut all = all.into_iter();
        let found = all.find(|(known, ..)| id.is_none_or(|id| id == known));
        let (.., device) = found.ok_or("that camera is not there any more")?;
        // SAFETY: a valid object.
        let source = unsafe { device.ActivateObject() }.map_err(why)?;
        Ok(Self { device, source })
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: valid objects. Without this the light of the camera could stay on.
        unsafe {
            let _ = self.source.Shutdown();
            let _ = self.device.ShutdownObject();
        }
    }
}

/// Encodes what the camera sees until sharing stops or nobody watches.
pub(crate) fn film(
    reader: &mut Reader,
    stop: &AtomicBool,
    give: &mut dyn FnMut(Result<Frame, String>) -> bool,
) -> Result<(), String> {
    let mut work: Option<(Encoder, (i32, i32))> = None;
    let mut since = 0;
    while let Some(picture) = reader.next(stop)? {
        // One that makes no whole picture when asked is replaced, because a new one begins with it.
        if since > WHOLE * 3 / 2 {
            work = None;
        }
        let size = (reader.form.width as i32, reader.form.height as i32);
        let encoder = match &mut work {
            Some((encoder, known)) if *known == size => encoder,
            work => {
                since = 0;
                let encoder = Encoder::software(size).map_err(why)?;
                &mut work.insert((encoder, size)).0
            }
        };
        if since >= WHOLE {
            encoder.ask_for_whole();
        }
        since += 1;
        for frame in encoder.encode_memory(&picture).map_err(why)? {
            if frame.key {
                since = 0;
            }
            if !give(Ok(frame)) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// What Windows says about each picture that was asked for.
type News = (HRESULT, u32, Option<IMFSample>);
/// Windows calls this from threads of its own, for one picture at a time. The objects it passes on
/// may be used from any thread.
#[implement(IMFSourceReaderCallback)]
struct Told(Sender<News>);
impl IMFSourceReaderCallback_Impl for Told_Impl {
    fn OnReadSample(
        &self,
        result: HRESULT,
        _: u32,
        flags: u32,
        _: i64,
        sample: Ref<'_, IMFSample>,
    ) -> Done<()> {
        // Nobody listens any more once the camera is going off.
        let _ = self.0.send((result, flags, sample.cloned()));
        Ok(())
    }
    fn OnFlush(&self, _: u32) -> Done<()> {
        Ok(())
    }
    fn OnEvent(&self, _: u32, _: Ref<'_, IMFMediaEvent>) -> Done<()> {
        Ok(())
    }
}

/// How the pictures come from Windows.
#[derive(Debug)]
struct Form {
    width: usize,
    height: usize,
    stride: usize,
}
/// Asks for one picture after the other, so that none wait here when the network is slow.
pub(crate) struct Reader {
    reader: IMFSourceReader,
    news: Receiver<News>,
    form: Form,
}
impl Reader {
    pub(crate) fn new(source: &IMFMediaSource) -> Done<Self> {
        let (tell, news) = channel();
        let told: IMFSourceReaderCallback = Told(tell).into();
        // SAFETY: valid objects and plain values throughout.
        unsafe {
            let mut about = None;
            MFCreateAttributes(&mut about, 2)?;
            let about = about.ok_or_else(Error::empty)?;
            about.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &told)?;
            // It also changes the size and the colours, not only the way they are written.
            about.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(source, &about)?;
            let native = native(&reader)?;
            reader
                .cast::<IMFSourceReaderEx>()?
                .SetNativeMediaType(VIDEO, &native)?;
            let wanted = |exact: bool| -> Done<IMFMediaType> {
                let kind = MFCreateMediaType()?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                if exact {
                    let (width, height) = size(&native)?;
                    let even = |side: u32| u64::from(side / 2 * 2);
                    kind.SetUINT64(&MF_MT_FRAME_SIZE, even(width) << 32 | even(height))?;
                    // As the encoder is told.
                    kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                    let range = MFNominalRange_16_235.0 as u32;
                    kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, range)?;
                }
                Ok(kind)
            };
            // Better slightly wrong colours than no picture.
            reader
                .SetCurrentMediaType(VIDEO, None, &wanted(true)?)
                .or_else(|_| reader.SetCurrentMediaType(VIDEO, None, &wanted(false)?))?;
            Ok(Self {
                form: form(&reader)?,
                reader,
                news,
            })
        }
    }

    /// The next picture: the brightness of every pixel, then the colours of every four. Absent
    /// once it should stop.
    pub(crate) fn next(&mut self, stop: &AtomicBool) -> Result<Option<Vec<u8>>, String> {
        let until = Instant::now() + PATIENCE;
        let mut asked = false;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            if Instant::now() > until {
                return Err("the camera gives no picture".into());
            }
            if !asked {
                // SAFETY: a valid object. The answer goes to `Told`.
                unsafe { self.reader.ReadSample(VIDEO, 0, None, None, None, None) }.map_err(why)?;
                asked = true;
            }
            let (result, flags, sample) = match self.news.recv_timeout(LOOK) {
                Ok(news) => news,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err("the camera went off".into()),
            };
            asked = false;
            result.ok().map_err(why)?;
            let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
            if has(MF_SOURCE_READERF_ERROR) || has(MF_SOURCE_READERF_ENDOFSTREAM) {
                return Err("the camera went off".into());
            }
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                self.form = form(&self.reader).map_err(why)?;
            }
            // Without one it was only a sign of life.
            if let Some(sample) = sample {
                let Form {
                    width,
                    height,
                    stride,
                } = self.form;
                let picture = packed(bytes(&sample).map_err(why)?, width, height, stride);
                return picture
                    .ok_or("the camera gives pictures of an unknown form".into())
                    .map(Some);
            }
        }
    }
}

fn size(kind: &IMFMediaType) -> Done<(u32, u32)> {
    // SAFETY: a valid object.
    let both = unsafe { kind.GetUINT64(&MF_MT_FRAME_SIZE)? };
    Ok(((both >> 32) as u32, both as u32))
}

/// The best of what the camera itself gives.
fn native(reader: &IMFSourceReader) -> Done<IMFMediaType> {
    // What Windows can surely turn into pictures. Some cameras give H.264 too.
    const KNOWN: [GUID; 8] = [
        MFVideoFormat_NV12,
        MFVideoFormat_YUY2,
        MFVideoFormat_UYVY,
        MFVideoFormat_I420,
        MFVideoFormat_IYUV,
        MFVideoFormat_RGB24,
        MFVideoFormat_RGB32,
        MFVideoFormat_MJPG,
    ];
    // SAFETY: valid objects. The list ends with an error.
    let all = (0..).map_while(|index| unsafe { reader.GetNativeMediaType(VIDEO, index) }.ok());
    let all = all.filter_map(|kind| {
        // SAFETY: a valid object.
        let (form, rate) = unsafe {
            let form = kind.GetGUID(&MF_MT_SUBTYPE).ok()?;
            (
                form,
                kind.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(30 << 32 | 1),
            )
        };
        let (width, height) = size(&kind).ok()?;
        let rate = (rate >> 32) as u32 / (rate as u32).max(1);
        KNOWN
            .contains(&form)
            .then_some((kind, (width, height, rate)))
    });
    let (mut kinds, forms): (Vec<_>, Vec<_>) = all.unzip();
    let best = form_for(&forms).ok_or_else(|| Error::from(MF_E_INVALIDMEDIATYPE))?;
    Ok(kinds.swap_remove(best))
}

fn form(reader: &IMFSourceReader) -> Done<Form> {
    // SAFETY: valid objects.
    unsafe {
        let kind = reader.GetCurrentMediaType(VIDEO)?;
        let (width, height) = size(&kind)?;
        let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE);
        let stride = stride.map_or(width, |stride| (stride as i32).unsigned_abs());
        Ok(Form {
            width: width as usize,
            height: height as usize,
            stride: stride as usize,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns none on, and computers without a camera have an empty list.
    #[test]
    fn cameras_are_named_and_ours_is_not_among_them() {
        for (id, name) in cameras() {
            assert!(!id.is_empty() && !name.starts_with(OURS), "{name}");
        }
        assert!(Camera::open(Some("nothing")).is_err());
    }
}
