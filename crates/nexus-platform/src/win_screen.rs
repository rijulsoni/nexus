//! Turns the main display of this PC into H.264 video. Windows hands over what is drawn, the
//! graphics chip brings it to the right size, and its encoder makes the video. Without such an
//! encoder Windows does that part in software. One thread does it all in turn, so that a slow
//! network makes the video less smooth but never late.
use crate::{
    video::{bits, fit, tidy, Room, AGAIN, EXTRA, PAUSE, RATE, USUAL},
    win_extra::Extra,
    win_input::numbered,
    win_sound::SoundShare,
};
use nexus_control::Frame;
use std::{
    mem::ManuallyDrop,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface, Result as Done, GUID},
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_UNKNOWN},
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        Media::MediaFoundation::*,
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
            },
            Variant::VARIANT,
        },
    },
};

/// A little less than a sixtieth of a second, so that no picture of the display is missed.
const PACE: Duration = Duration::from_millis(15);
/// How long to wait for a picture before looking whether sharing is over.
const LOOK: Duration = Duration::from_millis(100);
/// How long an encoder may take for a picture. One that needs longer waits for the next one.
const HELD: Duration = Duration::from_millis(100);
/// After so many pictures without video another encoder is tried.
const MISSES: u32 = 3;
/// Windows takes the display away while it asks for permission or changes its size.
const AWAY: Duration = Duration::from_secs(60);
const FIRST: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Wish {
    room: Option<Room>,
    share: Option<f32>,
    stop: bool,
}
type Wishes = Arc<Mutex<Wish>>;
fn wish(wishes: &Wishes) -> MutexGuard<'_, Wish> {
    wishes.lock().unwrap_or_else(|error| error.into_inner())
}
type Give<'a> = &'a mut dyn FnMut(Result<Frame, String>) -> bool;

/// Shows the screen until dropped.
pub struct ScreenShare(Wishes, #[allow(dead_code)] SoundShare);
impl Drop for ScreenShare {
    fn drop(&mut self) {
        wish(&self.0).stop = true;
    }
}
impl ScreenShare {
    /// Makes the pictures fit into so many pixels. Those that the viewer need not scale are the
    /// sharpest, and smaller ones are also faster.
    pub fn resize(&self, room: Room) {
        wish(&self.0).room = Some(room);
    }
    /// How much of the usual data each picture may take, up to 1. For slow networks.
    pub fn quality(&self, share: f32) {
        wish(&self.0).share = Some(share);
    }
    /// `give` gets every frame, or the reason why there are no more. It may wait, and returns
    /// false once nobody is watching. `hear` gets what this PC plays, and must not wait.
    pub fn start(
        give: impl FnMut(Result<Frame, String>) -> bool + Send + 'static,
        hear: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Self {
        let wishes = Wishes::default();
        let shared = wishes.clone();
        std::thread::spawn(move || {
            let mut give = give;
            if let Err(reason) = share(&shared, &mut give) {
                give(Err(reason));
            }
        });
        Self(wishes, SoundShare::start(hear))
    }
}

/// Windows needs this on the thread for as long as anything below is in use.
pub(crate) struct Media;
impl Media {
    pub fn start() -> Done<Self> {
        // SAFETY: undone once, by Drop or here.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            MFStartup(MF_VERSION, MFSTARTUP_FULL).inspect_err(|_| CoUninitialize())?;
        }
        Ok(Self)
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        // SAFETY: both were started on this thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn share(wishes: &Wishes, give: Give) -> Result<(), String> {
    let _media = Media::start().map_err(|error| format!("Windows has no video ready ({error})"))?;
    let mut now = Now {
        room: USUAL,
        share: 1.,
        encoder: 0,
        shown: Instant::now(),
        patience: FIRST,
    };
    // Outlasts a new beginning, or the display would go off and on with each.
    let mut extra = None;
    loop {
        if now.room.2 != EXTRA {
            extra = None;
        } else if extra.is_none() {
            extra = Some(Extra::new(now.room)?);
            now.shown = Instant::now();
        }
        // Everything begins anew when the display was taken away, because it may be another one.
        let error = match show(wishes, &mut now, give) {
            Ok(true) => continue,
            Ok(false) => return Ok(()),
            Err(error) => error,
        };
        if now.shown.elapsed() > now.patience {
            return Err(format!("this PC cannot show its screen ({error})"));
        }
        std::thread::sleep(LOOK * 2);
        if wish(wishes).stop {
            return Ok(());
        }
    }
}

/// What stays when everything begins anew.
struct Now {
    room: Room,
    share: f32,
    /// The first encoder that is worth trying.
    encoder: usize,
    shown: Instant,
    patience: Duration,
}

/// Ends well when sharing stops or nobody watches, or with true when the viewer wants another
/// display.
fn show(wishes: &Wishes, now: &mut Now, give: Give) -> Done<bool> {
    let mut screen = Screen::open(now.room.2)?;
    let mut work: Option<(Painter, Encoder)> = None;
    let (mut again, mut misses) = (0, 0);
    let mut due = Instant::now();
    loop {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        due = Instant::now() + PACE;
        let (room, share) = {
            let mut wish = wish(wishes);
            if wish.stop {
                return Ok(false);
            }
            (wish.room.take(), wish.share.take())
        };
        if let Some(share) = share {
            now.share = share;
            if let Some((_, encoder)) = &work {
                encoder.set_share(share);
            }
        }
        let room = room.filter(|room| *room != now.room);
        if let Some(room) = room {
            let other = room.2 != now.room.2;
            now.room = room;
            if other {
                return Ok(true);
            }
        }
        let mut drawn = screen.next(if again > 0 { PAUSE } else { LOOK })?;
        if room.is_some() {
            work = None;
            drawn = true;
        }
        let Some(desktop) = &screen.desktop else {
            if now.shown.elapsed() > now.patience {
                return Err(Error::new(
                    DXGI_ERROR_WAIT_TIMEOUT,
                    "Windows gave no picture",
                ));
            }
            continue;
        };
        if drawn || work.is_none() {
            again = AGAIN;
        } else if again > 0 {
            again -= 1;
        } else {
            now.shown = Instant::now();
            continue;
        }
        let (painter, encoder) = match &mut work {
            Some(work) => work,
            none => {
                let (width, height) = screen.size();
                let size = fit(width, height, 1., now.room);
                let painter = Painter::new(&screen.device, desktop, screen.turned, size)?;
                let encoder = Encoder::best(&screen.device, size, &mut now.encoder)?;
                encoder.set_share(now.share);
                misses = 0;
                drawn = true;
                none.insert((painter, encoder))
            }
        };
        if drawn {
            painter.paint()?;
        }
        let frames = match encoder.encode(painter) {
            Ok(frames) => frames,
            Err(error) if encoder.last => return Err(error),
            Err(_) => {
                misses = MISSES;
                Vec::new()
            }
        };
        if !frames.is_empty() {
            misses = 0;
            now.shown = Instant::now();
            now.patience = AWAY;
        } else if misses + 1 < MISSES || encoder.last {
            misses += 1;
        } else {
            // Video that comes a picture late is no use here.
            now.encoder += 1;
            work = None;
        }
        for frame in frames {
            if !give(Ok(frame)) {
                return Ok(false);
            }
        }
    }
}

struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    copies: IDXGIOutputDuplication,
    turned: DXGI_MODE_ROTATION,
    /// The last picture, to make another size of it when nothing new is drawn.
    desktop: Option<ID3D11Texture2D>,
}
impl Screen {
    fn open(number: u8) -> Done<Self> {
        let (adapter, output) = display(number)?;
        let (device, context) = device(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN)?;
        // SAFETY: valid objects.
        let copies = unsafe { output.DuplicateOutput(&device)? };
        // SAFETY: as above.
        let turned = unsafe { copies.GetDesc() }.Rotation;
        Ok(Self {
            device,
            context,
            copies,
            turned,
            desktop: None,
        })
    }

    /// The size of what is shown, as it is looked at.
    fn size(&self) -> (f64, f64) {
        let (width, height) = self.desktop.as_ref().map_or((2, 2), size_of_texture);
        let (width, height) = (f64::from(width), f64::from(height));
        if [DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE270].contains(&self.turned) {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Whether something was drawn in that time. The pointer is not part of the picture, because
    /// the viewer shows its own, which is never late.
    fn next(&mut self, patience: Duration) -> Done<bool> {
        let until = Instant::now() + patience;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut about = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut picture = None;
            // SAFETY: both places are valid to write.
            let got = unsafe {
                self.copies
                    .AcquireNextFrame(left.as_millis() as u32, &mut about, &mut picture)
            };
            match got {
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                got => got?,
            }
            let drawn = about.LastPresentTime != 0 || self.desktop.is_none();
            let kept = match picture {
                Some(picture) if drawn => self.keep(&picture),
                _ => Ok(()),
            };
            // SAFETY: the picture was handed over above.
            unsafe { self.copies.ReleaseFrame()? };
            kept?;
            if drawn {
                return Ok(true);
            }
            if left.is_zero() {
                return Ok(false);
            }
        }
    }

    fn keep(&mut self, picture: &IDXGIResource) -> Done<()> {
        let picture: ID3D11Texture2D = picture.cast()?;
        let desktop = match &mut self.desktop {
            Some(desktop) => desktop,
            none => {
                let (width, height) = size_of_texture(&picture);
                let mut about = texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM);
                about.BindFlags =
                    (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
                none.insert(new_texture(&self.device, &about)?)
            }
        };
        // SAFETY: both have the same size and format, because a change of the display ends this.
        unsafe { self.context.CopyResource(&*desktop, &picture) };
        Ok(())
    }
}

/// The display with that number, with the graphics chip that it is connected to.
fn display(number: u8) -> Done<(IDXGIAdapter, IDXGIOutput1)> {
    let wanted = numbered(number);
    // SAFETY: valid objects. Each list ends with an error.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for adapter in (0..).map_while(|index| factory.EnumAdapters(index).ok()) {
            for output in (0..).map_while(|index| adapter.EnumOutputs(index).ok()) {
                let about = output.GetDesc()?;
                let place = about.DesktopCoordinates;
                let place = Some((f64::from(place.left), f64::from(place.top)));
                if about.AttachedToDesktop.as_bool() && place == wanted {
                    return Ok((adapter, output.cast()?));
                }
            }
        }
    }
    Err(Error::new(DXGI_ERROR_NOT_FOUND, "no display is on"))
}

fn device(
    adapter: Option<&IDXGIAdapter>,
    kind: D3D_DRIVER_TYPE,
) -> Done<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    // SAFETY: the places are valid to write.
    unsafe {
        D3D11CreateDevice(
            adapter,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    let (device, context) = (made(device)?, made(context)?);
    // The encoder uses it from threads of its own.
    // SAFETY: a valid object.
    let _ = unsafe {
        device
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true)
    };
    Ok((device, context))
}

fn made<T>(object: Option<T>) -> Done<T> {
    object.ok_or_else(|| Error::new(DXGI_ERROR_NOT_FOUND, "Windows made nothing"))
}

fn texture(width: u32, height: u32, format: DXGI_FORMAT) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        ..Default::default()
    }
}
fn new_texture(device: &ID3D11Device, about: &D3D11_TEXTURE2D_DESC) -> Done<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: valid objects, and no data to begin with.
    unsafe { device.CreateTexture2D(about, None, Some(&mut texture))? };
    made(texture)
}
fn size_of_texture(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut about = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: the place is valid to write.
    unsafe { texture.GetDesc(&mut about) };
    (about.Width, about.Height)
}

/// Brings the desktop to the size and the colours of the video, on the graphics chip.
struct Painter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    from: ID3D11VideoProcessorInputView,
    /// Several, because an encoder may still read the last one.
    to: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    now: usize,
    size: (i32, i32),
    readable: Option<ID3D11Texture2D>,
}
impl Painter {
    fn new(
        device: &ID3D11Device,
        desktop: &ID3D11Texture2D,
        turned: DXGI_MODE_ROTATION,
        size: (i32, i32),
    ) -> Done<Self> {
        let maker: ID3D11VideoDevice = device.cast()?;
        let (width, height) = size_of_texture(desktop);
        let rate = DXGI_RATIONAL {
            Numerator: RATE as u32,
            Denominator: 1,
        };
        let about = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: rate,
            OutputWidth: size.0 as u32,
            OutputHeight: size.1 as u32,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
        };
        // SAFETY: valid objects and plain values throughout.
        unsafe {
            let context = device.GetImmediateContext()?;
            let video: ID3D11VideoContext = context.cast()?;
            let list = maker.CreateVideoProcessorEnumerator(&about)?;
            let processor = maker.CreateVideoProcessor(&list, 0)?;
            video.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            // All zero: every value of a colour is in use.
            let screen = D3D11_VIDEO_PROCESSOR_COLOR_SPACE::default();
            video.VideoProcessorSetStreamColorSpace(&processor, 0, &screen);
            // BT.709 with values from 16 to 235, which a decoder takes for granted.
            let usual = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                _bitfield: 1 << 2 | 1 << 4,
            };
            video.VideoProcessorSetOutputColorSpace(&processor, &usual);
            let turn = match turned {
                DXGI_MODE_ROTATION_ROTATE90 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_90),
                DXGI_MODE_ROTATION_ROTATE180 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_180),
                DXGI_MODE_ROTATION_ROTATE270 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_270),
                _ => None,
            };
            if let Some(turn) = turn {
                video.VideoProcessorSetStreamRotation(&processor, 0, true, turn);
            }
            let about = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let mut from = None;
            maker.CreateVideoProcessorInputView(desktop, &list, &about, Some(&mut from))?;
            let about = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let mut to = Vec::new();
            for _ in 0..4 {
                let mut wanted = texture(size.0 as u32, size.1 as u32, DXGI_FORMAT_NV12);
                wanted.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32;
                let picture = new_texture(device, &wanted).or_else(|_| {
                    // Not every graphics chip knows encoders.
                    wanted.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
                    new_texture(device, &wanted)
                })?;
                let mut view = None;
                maker.CreateVideoProcessorOutputView(&picture, &list, &about, Some(&mut view))?;
                to.push((picture, made(view)?));
            }
            Ok(Self {
                device: device.clone(),
                context,
                video,
                processor,
                from: made(from)?,
                to,
                now: 0,
                size,
                readable: None,
            })
        }
    }

    fn paint(&mut self) -> Done<()> {
        self.now = (self.now + 1) % self.to.len();
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.from.clone())),
            ..Default::default()
        };
        // SAFETY: valid objects. The view is let go of once, afterwards.
        unsafe {
            let to = &self.to[self.now].1;
            let streams = std::slice::from_ref(&stream);
            let painted = self
                .video
                .VideoProcessorBlt(&self.processor, to, 0, streams);
            ManuallyDrop::drop(&mut stream.pInputSurface);
            painted
        }
    }

    fn picture(&self) -> &ID3D11Texture2D {
        &self.to[self.now].0
    }

    /// The picture in memory, for an encoder that is no part of the graphics chip: the brightness
    /// of every pixel, then the colours of every four.
    fn read(&mut self) -> Done<Vec<u8>> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let readable = match &mut self.readable {
            Some(readable) => readable,
            none => {
                let mut about = texture(width as u32, height as u32, DXGI_FORMAT_NV12);
                about.Usage = D3D11_USAGE_STAGING;
                about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                none.insert(new_texture(&self.device, &about)?)
            }
        };
        let mut all = Vec::with_capacity(width * height * 3 / 2);
        let mut place = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Windows keeps the rows of both parts one after another, `RowPitch` apart, and
        // they are only read until they are let go of.
        unsafe {
            self.context.CopyResource(&*readable, &self.to[self.now].0);
            self.context
                .Map(&*readable, 0, D3D11_MAP_READ, 0, Some(&mut place))?;
            for row in 0..height * 3 / 2 {
                let start = place.pData.cast::<u8>().add(row * place.RowPitch as usize);
                all.extend_from_slice(std::slice::from_raw_parts(start, width));
            }
            self.context.Unmap(&*readable, 0);
        }
        Ok(all)
    }
}

pub(crate) struct Encoder {
    size: (i32, i32),
    encoder: IMFTransform,
    /// Tells when it wants a picture and when it has video. Absent in software.
    events: Option<IMFMediaEventGenerator>,
    _manager: Option<IMFDXGIDeviceManager>,
    /// Its names for what goes in and what comes out.
    ends: (u32, u32),
    /// Room for the video of a picture. Absent when it brings its own.
    room: Option<u32>,
    wants: u32,
    ready: u32,
    begun: Instant,
    /// When the last picture was encoded, in units of 100 nanoseconds.
    time: i64,
    /// There is no other to try.
    last: bool,
}

impl Encoder {
    /// The first that works, beginning with number `from`.
    fn best(device: &ID3D11Device, size: (i32, i32), from: &mut usize) -> Done<Self> {
        let chips = chips().unwrap_or_default();
        while let Some(chip) = chips.get(*from) {
            // SAFETY: a valid object.
            let encoder = unsafe { chip.ActivateObject::<IMFTransform>() };
            if let Ok(encoder) = encoder.and_then(|encoder| Self::new(encoder, Some(device), size))
            {
                return Ok(encoder);
            }
            *from += 1;
        }
        Self::software(size)
    }

    pub(crate) fn software(size: (i32, i32)) -> Done<Self> {
        // SAFETY: the class makes such objects.
        let encoder =
            unsafe { CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)? };
        Self::new(encoder, None, size)
    }

    fn new(encoder: IMFTransform, device: Option<&ID3D11Device>, size: (i32, i32)) -> Done<Self> {
        // SAFETY: valid objects and plain values throughout.
        unsafe {
            let (mut events, mut manager) = (None, None);
            if let Ok(about) = encoder.GetAttributes() {
                let _ = about.SetUINT32(&MF_LOW_LATENCY, 1);
                if device.is_some() {
                    about.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
                }
            }
            if let Some(device) = device {
                events = Some(encoder.cast::<IMFMediaEventGenerator>()?);
                let mut token = 0;
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.as_ref().ok_or_else(Error::empty)?;
                manager.ResetDevice(device, token)?;
                encoder.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            }
            let (mut input, mut output) = ([0], [0]);
            // Most have fixed names and say that they do not know this question.
            let ends = match encoder.GetStreamIDs(&mut input, &mut output) {
                Ok(()) => (input[0], output[0]),
                Err(_) => (0, 0),
            };
            let bits = bits(size, 1.);
            // Some take these only before they know the video, others only after.
            wishes(&encoder, bits);
            let video = kind(&MFVideoFormat_H264, size)?;
            video.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            video.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            encoder.SetOutputType(ends.1, &video, 0)?;
            encoder.SetInputType(ends.0, &kind(&MFVideoFormat_NV12, size)?, 0)?;
            wishes(&encoder, bits);
            let about = encoder.GetOutputStreamInfo(ends.1)?;
            let own =
                MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
            let room = (about.dwFlags & own as u32 == 0)
                .then(|| about.cbSize.max((size.0 * size.1 * 2) as u32));
            encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                size,
                encoder,
                last: events.is_none(),
                events,
                _manager: manager,
                ends,
                room,
                wants: 0,
                ready: 0,
                begun: Instant::now(),
                time: -1,
            })
        }
    }

    /// An encoder that cannot change on the way keeps what it has.
    fn set_share(&self, share: f32) {
        if let Ok(settings) = self.encoder.cast::<ICodecAPI>() {
            let bits = VARIANT::from(bits(self.size, share));
            // SAFETY: a valid object, and a value of the type that Windows documents.
            let _ = unsafe { settings.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &bits) };
        }
    }

    /// The next picture needs none before it.
    pub(crate) fn ask_for_whole(&self) {
        if let Ok(settings) = self.encoder.cast::<ICodecAPI>() {
            let yes = VARIANT::from(1u32);
            // SAFETY: a valid object, and a value of the type that Windows documents.
            let _ = unsafe { settings.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &yes) };
        }
    }

    /// Empty when the encoder left the picture out or keeps it for now.
    fn encode(&mut self, painter: &mut Painter) -> Done<Vec<Frame>> {
        if self.events.is_none() {
            let picture = painter.read()?;
            return self.encode_memory(&picture);
        }
        // SAFETY: a valid texture, which stays as it is until three others were painted.
        let sample = unsafe {
            let buffer =
                MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, painter.picture(), 0, false)?;
            buffer.SetCurrentLength(buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            self.sample(&buffer)?
        };
        let until = Instant::now() + HELD;
        if !self.wait(until, |now| now.wants > 0)? {
            return Ok(Vec::new());
        }
        self.wants -= 1;
        // SAFETY: the encoder keeps the sample for as long as it needs it.
        unsafe { self.encoder.ProcessInput(self.ends.0, &sample, 0)? };
        self.wait(until, |now| now.ready > 0)?;
        let mut frames = Vec::new();
        while self.ready > 0 {
            self.ready -= 1;
            frames.extend(self.take()?);
        }
        Ok(frames)
    }

    pub(crate) fn encode_memory(&mut self, picture: &[u8]) -> Done<Vec<Frame>> {
        // SAFETY: the buffer is as large as the picture, and let go of before it is used.
        unsafe {
            let buffer = MFCreateMemoryBuffer(picture.len() as u32)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            to.copy_from_nonoverlapping(picture.as_ptr(), picture.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(picture.len() as u32)?;
            let sample = self.sample(&buffer)?;
            self.encoder.ProcessInput(self.ends.0, &sample, 0)?;
        }
        let mut frames = Vec::new();
        while let Some(frame) = self.take()? {
            frames.push(frame);
        }
        Ok(frames)
    }

    fn sample(&mut self, buffer: &IMFMediaBuffer) -> Done<IMFSample> {
        // The true time. Otherwise a picture after a rest gets no more data than one in motion.
        let now = self.begun.elapsed().as_nanos() as i64 / 100;
        self.time = now.max(self.time + 1);
        // SAFETY: valid objects and plain values.
        unsafe {
            let sample = MFCreateSample()?;
            sample.AddBuffer(buffer)?;
            sample.SetSampleTime(self.time)?;
            sample.SetSampleDuration(10_000_000 / i64::from(RATE))?;
            Ok(sample)
        }
    }

    /// Whether it came to that in time.
    fn wait(&mut self, until: Instant, enough: impl Fn(&Self) -> bool) -> Done<bool> {
        loop {
            // SAFETY: a valid object, which is asked without waiting.
            while let Some(event) = self
                .events
                .as_ref()
                .map(|events| unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) })
            {
                let event = match event {
                    Err(error) if error.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                    event => event?,
                };
                // SAFETY: a valid object.
                let kind = unsafe {
                    event.GetStatus()?.ok()?;
                    event.GetType()? as i32
                };
                self.wants += u32::from(kind == METransformNeedInput.0);
                self.ready += u32::from(kind == METransformHaveOutput.0);
            }
            if enough(self) {
                return Ok(true);
            }
            if Instant::now() >= until {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    /// The next video that is ready, if any.
    fn take(&mut self) -> Done<Option<Frame>> {
        loop {
            // SAFETY: valid objects. What the encoder puts into `out` is taken over exactly once.
            let (result, sample) = unsafe {
                let sample = match self.room {
                    Some(room) => {
                        let sample = MFCreateSample()?;
                        sample.AddBuffer(&MFCreateMemoryBuffer(room)?)?;
                        Some(sample)
                    }
                    None => None,
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: self.ends.1,
                    pSample: ManuallyDrop::new(sample),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.encoder.ProcessOutput(0, &mut out, &mut status);
                let [out] = out;
                drop(ManuallyDrop::into_inner(out.pEvents));
                (result, ManuallyDrop::into_inner(out.pSample))
            };
            match result {
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // SAFETY: valid objects.
                    unsafe {
                        let video = self.encoder.GetOutputAvailableType(self.ends.1, 0)?;
                        self.encoder.SetOutputType(self.ends.1, &video, 0)?;
                    }
                    if self.events.is_some() {
                        // It tells once more that it has video.
                        return Ok(None);
                    }
                }
                Err(error) => return Err(error),
                Ok(()) => {
                    let Some(sample) = sample else {
                        return Ok(None);
                    };
                    return Ok(tidy(&bytes(&sample)?, &self.header()));
                }
            }
        }
    }

    /// What a decoder has to know, if the encoder says it beside the video.
    fn header(&self) -> Vec<u8> {
        let read = || -> Done<Vec<u8>> {
            // SAFETY: the place is as large as the encoder says.
            unsafe {
                let video = self.encoder.GetOutputCurrentType(self.ends.1)?;
                let size = video.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)?;
                let mut header = vec![0; size as usize];
                video.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None)?;
                Ok(header)
            }
        };
        read().unwrap_or_default()
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: a valid object. Encoders of video chips keep threads until they are told.
        unsafe {
            let _ = self
                .encoder
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(encoder) = self.encoder.cast::<IMFShutdown>() {
                let _ = encoder.Shutdown();
            }
        }
    }
}

/// The encoders of the graphics chips, the best one first.
fn chips() -> Done<Vec<IMFActivate>> {
    let kind = |form| MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: form,
    };
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: Windows makes a list of `count`, whose parts are taken over once before it is freed.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&kind(MFVideoFormat_NV12)),
            Some(&kind(MFVideoFormat_H264)),
            &mut list,
            &mut count,
        )?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let chips = (0..count as usize).filter_map(|index| list.add(index).read());
        let chips = chips.collect();
        CoTaskMemFree(Some(list.cast()));
        Ok(chips)
    }
}

pub(crate) fn kind(form: &GUID, (width, height): (i32, i32)) -> Done<IMFMediaType> {
    let two = |first: i32, second: i32| (first as u64) << 32 | second as u64;
    // SAFETY: plain values of the types that Windows documents.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, form)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, two(width, height))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, two(RATE, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, two(1, 1))?;
        for (key, value) in [
            (&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0),
            (&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
            (&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0),
            (&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
            (&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
        ] {
            kind.SetUINT32(key, value as u32)?;
        }
        Ok(kind)
    }
}

/// No encoder knows all of these, and each works without them, only less well.
fn wishes(encoder: &IMFTransform, bits: u32) {
    let Ok(settings) = encoder.cast::<ICodecAPI>() else {
        return;
    };
    for (key, value) in [
        (CODECAPI_AVLowLatencyMode, VARIANT::from(true)),
        (
            CODECAPI_AVEncCommonRateControlMode,
            VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
        ),
        (CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(bits)),
        (CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32)),
        // Nothing gets lost on the way, so whole pictures are hardly needed. Each one is large
        // enough to be felt as a hitch.
        (CODECAPI_AVEncMPVGOPSize, VARIANT::from(RATE as u32 * 60)),
    ] {
        // SAFETY: a valid object, and values of the types that Windows documents.
        let _ = unsafe { settings.SetValue(&key, &value) };
    }
}

pub(crate) fn bytes(sample: &IMFSample) -> Done<Vec<u8>> {
    // SAFETY: the bytes are only read until they are let go of.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut start, mut size) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut start, None, Some(&mut size))?;
        let bytes = std::slice::from_raw_parts(start, size as usize).to_vec();
        buffer.Unlock()?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    //! These use drawn pictures. The screen is never looked at.
    use super::*;
    use crate::video::START;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    #[test]
    fn pictures_become_video_at_once() {
        let _media = Media::start().unwrap();
        let mut encoder = Encoder::software((640, 400)).unwrap();
        for index in 0..30 {
            // Grey, with a white bar that moves.
            let mut picture = vec![128u8; 640 * 400 * 3 / 2];
            for row in picture[..640 * 400].chunks_mut(640) {
                row[index * 20..][..40].fill(235);
            }
            let frames = encoder.encode_memory(&picture).unwrap();
            assert_eq!(frames.len(), 1, "picture {index} is held back");
            assert_eq!(frames[0].key, index == 0);
            assert_eq!(frames[0].data[..4], START);
            assert_eq!(frames[0].data[4] & 0x1F == 7, frames[0].key);
        }
    }

    #[test]
    fn the_desktop_gets_the_size_and_colours_of_the_video() {
        let _media = Media::start().unwrap();
        // Windows draws in software here, which not every version can do for video.
        let Ok((device, _)) = device(None, D3D_DRIVER_TYPE_WARP) else {
            eprintln!("skipped: no video in software");
            return;
        };
        let mut about = texture(800, 600, DXGI_FORMAT_B8G8R8A8_UNORM);
        about.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
        // Blue, green, red: pure red all over.
        let red = [0u8, 0, 255, 255].repeat(800 * 600);
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: red.as_ptr().cast(),
            SysMemPitch: 800 * 4,
            SysMemSlicePitch: 0,
        };
        let mut desktop = None;
        unsafe {
            device
                .CreateTexture2D(&about, Some(&data), Some(&mut desktop))
                .unwrap()
        };
        let desktop = desktop.unwrap();
        let painter = Painter::new(&device, &desktop, DXGI_MODE_ROTATION_IDENTITY, (400, 300));
        let Ok(mut painter) = painter else {
            eprintln!("skipped: no video in software");
            return;
        };
        painter.paint().unwrap();
        let picture = painter.read().unwrap();
        assert_eq!(picture.len(), 400 * 300 * 3 / 2);
        // Red in BT.709 with values from 16 to 235.
        let near = |value: u8, wanted: u8| value.abs_diff(wanted) <= 3;
        assert!(near(picture[400 * 150 + 200], 63), "{}", picture[60_200]);
        let colours = &picture[400 * 300 + 400 * 75 + 200..][..2];
        assert!(
            near(colours[0], 102) && near(colours[1], 240),
            "{colours:?}"
        );
    }
}
