//! What Windows asks of a camera. Its service makes an `Activate`, that makes a `Source`, and
//! that has one `Stream`. A thread hands over a picture for each one that is asked for.
#![allow(non_snake_case)]
use crate::{dark, CLASS, HEIGHT, PICTURE, PIPE, RATE, WIDTH};
use std::{
    collections::VecDeque,
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, ERROR_SET_NOT_FOUND, E_INVALIDARG,
        E_POINTER, S_FALSE,
    },
    Media::{
        KernelStreaming::{
            IKsControl, IKsControl_Impl, KSCAMERAPROFILE_Legacy, KSIDENTIFIER,
            PINNAME_VIDEO_CAPTURE,
        },
        MediaFoundation::*,
    },
    System::{
        Com::{
            CoInitializeEx, CoUninitialize, IClassFactory, IClassFactory_Impl,
            StructuredStorage::PROPVARIANT, COINIT_MULTITHREADED,
        },
        Variant::VT_EMPTY,
    },
};
use windows_core::{
    implement, w, ComObject, ComObjectInner, Error, IUnknown, Interface, Ref, Result, BOOL, GUID,
    HRESULT, PCWSTR, PWSTR,
};

const PACE: Duration = Duration::from_nanos(1_000_000_000 / RATE as u64);
/// How often to look for NEXUS while it gives no pictures.
const LOOK: Duration = Duration::from_millis(300);

/// Windows asks here for the camera, by its class.
///
/// # Safety
/// The pointers must be valid, as COM promises.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    interface: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || interface.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked above.
    unsafe {
        *out = std::ptr::null_mut();
        if *class != GUID::from_u128(CLASS) {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IUnknown::from(Factory).query(interface, out)
    }
}

/// Threads of this library may still be ending, so it stays until the service ends.
#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[implement(IClassFactory)]
struct Factory;
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        interface: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || interface.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: both were checked.
        unsafe {
            *out = std::ptr::null_mut();
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let about = attributes()?;
            about.SetGUID(&MFT_TRANSFORM_CLSID_Attribute, &GUID::from_u128(CLASS))?;
            IUnknown::from(Activate(about)).query(interface, out).ok()
        }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

fn attributes() -> Result<IMFAttributes> {
    let mut made = None;
    // SAFETY: a valid place for the result.
    unsafe { MFCreateAttributes(&mut made, 4)? };
    made.ok_or_else(Error::empty)
}

/// Windows writes what it knows about the camera here before it asks for the source.
#[implement(IMFActivate)]
struct Activate(IMFAttributes);

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, interface: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if out.is_null() || interface.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: both were checked.
        unsafe {
            *out = std::ptr::null_mut();
            let source = Source::new(&self.0)?;
            source.to_interface::<IUnknown>().query(interface, out).ok()
        }
    }
    fn ShutdownObject(&self) -> Result<()> {
        Ok(())
    }
    fn DetachObject(&self) -> Result<()> {
        Ok(())
    }
}

/// Hands a call on as it came, to an object that Windows made.
macro_rules! pass {
    ($me:ident.$name:ident($($value:expr),*)) => {
        // SAFETY: a valid object, and the caller promises the same for the values.
        unsafe { (Interface::vtable(&$me.0).$name)(Interface::as_raw(&$me.0), $($value),*).ok() }
    };
}
/// The same for calls with a result.
macro_rules! ask {
    ($me:ident.$name:ident($($value:expr),*)) => {{
        let mut result = Default::default();
        pass!($me.$name($($value,)* &mut result)).map(|()| result)
    }};
}

impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, key: *const GUID, value: *mut PROPVARIANT) -> Result<()> {
        pass!(self.GetItem(key, value))
    }
    fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        ask!(self.GetItemType(key))
    }
    fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        ask!(self.CompareItem(key, value))
    }
    fn Compare(
        &self,
        other: Ref<'_, IMFAttributes>,
        how: MF_ATTRIBUTES_MATCH_TYPE,
    ) -> Result<BOOL> {
        let other = other.ok()?.as_raw();
        ask!(self.Compare(other, how))
    }
    fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
        ask!(self.GetUINT32(key))
    }
    fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
        ask!(self.GetUINT64(key))
    }
    fn GetDouble(&self, key: *const GUID) -> Result<f64> {
        ask!(self.GetDouble(key))
    }
    fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
        ask!(self.GetGUID(key))
    }
    fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
        ask!(self.GetStringLength(key))
    }
    fn GetString(&self, key: *const GUID, to: PWSTR, room: u32, size: *mut u32) -> Result<()> {
        pass!(self.GetString(key, to, room, size))
    }
    fn GetAllocatedString(&self, key: *const GUID, to: *mut PWSTR, size: *mut u32) -> Result<()> {
        pass!(self.GetAllocatedString(key, to, size))
    }
    fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
        ask!(self.GetBlobSize(key))
    }
    fn GetBlob(&self, key: *const GUID, to: *mut u8, room: u32, size: *mut u32) -> Result<()> {
        pass!(self.GetBlob(key, to, room, size))
    }
    fn GetAllocatedBlob(&self, key: *const GUID, to: *mut *mut u8, size: *mut u32) -> Result<()> {
        pass!(self.GetAllocatedBlob(key, to, size))
    }
    fn GetUnknown(
        &self,
        key: *const GUID,
        interface: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        pass!(self.GetUnknown(key, interface, out))
    }
    fn SetItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        pass!(self.SetItem(key, value))
    }
    fn DeleteItem(&self, key: *const GUID) -> Result<()> {
        pass!(self.DeleteItem(key))
    }
    fn DeleteAllItems(&self) -> Result<()> {
        pass!(self.DeleteAllItems())
    }
    fn SetUINT32(&self, key: *const GUID, value: u32) -> Result<()> {
        pass!(self.SetUINT32(key, value))
    }
    fn SetUINT64(&self, key: *const GUID, value: u64) -> Result<()> {
        pass!(self.SetUINT64(key, value))
    }
    fn SetDouble(&self, key: *const GUID, value: f64) -> Result<()> {
        pass!(self.SetDouble(key, value))
    }
    fn SetGUID(&self, key: *const GUID, value: *const GUID) -> Result<()> {
        pass!(self.SetGUID(key, value))
    }
    fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
        pass!(self.SetString(key, *value))
    }
    fn SetBlob(&self, key: *const GUID, value: *const u8, size: u32) -> Result<()> {
        pass!(self.SetBlob(key, value, size))
    }
    fn SetUnknown(&self, key: *const GUID, value: Ref<'_, IUnknown>) -> Result<()> {
        let value = value
            .as_ref()
            .map_or(std::ptr::null_mut(), Interface::as_raw);
        pass!(self.SetUnknown(key, value))
    }
    fn LockStore(&self) -> Result<()> {
        pass!(self.LockStore())
    }
    fn UnlockStore(&self) -> Result<()> {
        pass!(self.UnlockStore())
    }
    fn GetCount(&self) -> Result<u32> {
        ask!(self.GetCount())
    }
    fn GetItemByIndex(&self, index: u32, key: *mut GUID, value: *mut PROPVARIANT) -> Result<()> {
        pass!(self.GetItemByIndex(index, key, value))
    }
    fn CopyAllItems(&self, to: Ref<'_, IMFAttributes>) -> Result<()> {
        let to = to.ok()?.as_raw();
        pass!(self.CopyAllItems(to))
    }
}

fn locked<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(|error| error.into_inner())
}

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl)]
struct Source {
    events: IMFMediaEventQueue,
    about: IMFAttributes,
    about_stream: IMFAttributes,
    offer: IMFPresentationDescriptor,
    state: Mutex<State>,
}
struct State {
    /// Absent once it was shut down.
    stream: Option<ComObject<Stream>>,
    /// Windows got to know the stream.
    told: bool,
}

impl Source {
    fn new(known: &IMFAttributes) -> Result<ComObject<Self>> {
        // SAFETY: valid objects and plain values of the types that Windows documents.
        unsafe {
            let about = attributes()?;
            known.CopyAllItems(&about)?;
            // Tells which uses the stream suits. Windows does without it too.
            if let Ok(uses) = uses() {
                about.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &uses)?;
            }
            let form = form()?;
            let descriptor = MFCreateStreamDescriptor(0, &[Some(form.clone())])?;
            descriptor
                .GetMediaTypeHandler()?
                .SetCurrentMediaType(&form)?;
            let about_stream = attributes()?;
            for about in [&about_stream, &descriptor.cast::<IMFAttributes>()?] {
                about.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
                about.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
                about.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
                about.SetUINT32(
                    &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
                    MFFrameSourceTypes_Color.0 as u32,
                )?;
            }
            let offer = MFCreatePresentationDescriptor(Some(&[Some(descriptor.clone())]))?;
            offer.SelectStream(0)?;
            let source = Self {
                events: MFCreateEventQueue()?,
                about,
                about_stream,
                offer,
                state: Mutex::new(State {
                    stream: None,
                    told: false,
                }),
            }
            .into_object();
            let stream = Stream {
                events: MFCreateEventQueue()?,
                source: Mutex::new(Some(source.to_interface::<IMFMediaSourceEx>().into())),
                descriptor,
                running: Mutex::new(None),
            };
            locked(&source.state).stream = Some(stream.into_object());
            Ok(source)
        }
    }
    fn stream(&self) -> Result<ComObject<Stream>> {
        let state = locked(&self.state);
        state.stream.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }
}

fn form() -> Result<IMFMediaType> {
    let two = |first: u32, second: u32| u64::from(first) << 32 | u64::from(second);
    // SAFETY: plain values of the types that Windows documents.
    unsafe {
        let form = MFCreateMediaType()?;
        form.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        form.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        form.SetUINT64(&MF_MT_FRAME_SIZE, two(WIDTH as u32, HEIGHT as u32))?;
        form.SetUINT64(&MF_MT_FRAME_RATE, two(RATE, 1))?;
        form.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, two(1, 1))?;
        for (key, value) in [
            (&MF_MT_DEFAULT_STRIDE, WIDTH as i32),
            (&MF_MT_SAMPLE_SIZE, PICTURE as i32),
            (&MF_MT_FIXED_SIZE_SAMPLES, 1),
            (&MF_MT_ALL_SAMPLES_INDEPENDENT, 1),
            (&MF_MT_AVG_BITRATE, (PICTURE * 8) as i32 * RATE as i32),
            (&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0),
            (&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
            (&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0),
            (&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
            (&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
        ] {
            form.SetUINT32(key, value as u32)?;
        }
        Ok(form)
    }
}

fn uses() -> Result<IMFSensorProfileCollection> {
    // SAFETY: valid objects and constant texts.
    unsafe {
        let all = MFCreateSensorProfileCollection()?;
        let one = MFCreateSensorProfile(&KSCAMERAPROFILE_Legacy, 0, None)?;
        one.AddProfileFilter(0, w!("((RES==;FRT<=30,1;SUT==))"))?;
        all.AddProfile(&one)?;
        Ok(all)
    }
}

/// Both objects tell what happens through a queue that Windows made. After its shutdown it
/// answers everything with the right error.
macro_rules! events {
    ($name:ident) => {
        impl IMFMediaEventGenerator_Impl for $name {
            fn GetEvent(
                &self,
                how: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
            ) -> Result<IMFMediaEvent> {
                // SAFETY: a valid object. No lock is held, because this may wait.
                unsafe { self.events.GetEvent(how.0) }
            }
            fn BeginGetEvent(
                &self,
                callback: Ref<'_, IMFAsyncCallback>,
                state: Ref<'_, IUnknown>,
            ) -> Result<()> {
                // SAFETY: valid objects.
                unsafe { self.events.BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }
            fn EndGetEvent(&self, result: Ref<'_, IMFAsyncResult>) -> Result<IMFMediaEvent> {
                // SAFETY: valid objects.
                unsafe { self.events.EndGetEvent(result.as_ref()) }
            }
            fn QueueEvent(
                &self,
                kind: u32,
                extended: *const GUID,
                status: HRESULT,
                value: *const PROPVARIANT,
            ) -> Result<()> {
                // SAFETY: the caller promises valid pointers.
                unsafe {
                    self.events
                        .QueueEventParamVar(kind, extended, status, value)
                }
            }
        }
    };
}
events!(Source_Impl);
events!(Stream_Impl);

fn tell(events: &IMFMediaEventQueue, kind: MF_EVENT_TYPE, value: &PROPVARIANT) -> Result<()> {
    // SAFETY: valid objects, which are copied.
    unsafe { events.QueueEventParamVar(kind.0 as u32, &GUID::zeroed(), HRESULT(0), value) }
}
fn hand(events: &IMFMediaEventQueue, kind: MF_EVENT_TYPE, object: &IUnknown) -> Result<()> {
    // SAFETY: valid objects.
    unsafe { events.QueueEventParamUnk(kind.0 as u32, &GUID::zeroed(), HRESULT(0), object) }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.stream()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }
    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.stream()?;
        // SAFETY: a valid object.
        unsafe { self.offer.Clone() }
    }
    fn Start(
        &self,
        offer: Ref<'_, IMFPresentationDescriptor>,
        units: *const GUID,
        from: *const PROPVARIANT,
    ) -> Result<()> {
        let offer = offer.ok()?;
        // SAFETY: the caller promises valid pointers, and null is looked for.
        unsafe {
            if !units.is_null() && *units != GUID::zeroed() {
                return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
            }
            let live = from.is_null() || (*from).vt() == VT_EMPTY;
            let stream = self.stream()?;
            let (mut chosen, mut descriptor) = (BOOL(0), None);
            offer.GetStreamDescriptorByIndex(0, &mut chosen, &mut descriptor)?;
            let now = PROPVARIANT::from(MFGetSystemTime());
            if chosen.as_bool() {
                let known = std::mem::replace(&mut locked(&self.state).told, true);
                let kind = if known { MEUpdatedStream } else { MENewStream };
                hand(&self.events, kind, &stream.to_interface())?;
                tell(
                    &self.events,
                    MESourceStarted,
                    if live { &now } else { &*from },
                )?;
                stream.run();
                tell(&stream.events, MEStreamStarted, &now)
            } else {
                stream.rest();
                tell(&self.events, MESourceStarted, &now)
            }
        }
    }
    fn Stop(&self) -> Result<()> {
        let stream = self.stream()?;
        if stream.rest() {
            tell(&stream.events, MEStreamStopped, &PROPVARIANT::default())?;
        }
        tell(&self.events, MESourceStopped, &PROPVARIANT::default())
    }
    fn Pause(&self) -> Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }
    fn Shutdown(&self) -> Result<()> {
        let stream = locked(&self.state).stream.take().ok_or(MF_E_SHUTDOWN)?;
        stream.rest();
        // The two hold each other until here.
        let source = locked(&stream.source).take();
        // SAFETY: valid objects. `source` keeps this one until the end of the function.
        unsafe {
            let _ = stream.events.Shutdown();
            let _ = self.events.Shutdown();
        }
        drop(source);
        Ok(())
    }
}
impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.stream()?;
        Ok(self.about.clone())
    }
    fn GetStreamAttributes(&self, stream: u32) -> Result<IMFAttributes> {
        self.stream()?;
        if stream != 0 {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        Ok(self.about_stream.clone())
    }
    /// The pictures are in ordinary memory, so there is no use for the graphics chip.
    fn SetD3DManager(&self, _: Ref<'_, IUnknown>) -> Result<()> {
        Ok(())
    }
}
impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _: *const GUID, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}
/// There is nothing to set, such as brightness. Windows asks all the same.
impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.into())
    }
    fn KsMethod(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.into())
    }
    fn KsEvent(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.into())
    }
}

#[implement(IMFMediaStream2)]
struct Stream {
    events: IMFMediaEventQueue,
    /// Absent once the source was shut down.
    source: Mutex<Option<IMFMediaSource>>,
    descriptor: IMFStreamDescriptor,
    running: Mutex<Option<Arc<Run>>>,
}
impl Stream {
    fn run(&self) {
        let mut running = locked(&self.running);
        if running.is_none() {
            let run = Arc::new(Run::default());
            let feed = run.clone();
            std::thread::spawn(move || feed.receive());
            let (work, events) = (run.clone(), Shared(self.events.clone()));
            std::thread::spawn(move || work.serve(events));
            *running = Some(run);
        }
    }
    /// Whether it was running.
    fn rest(&self) -> bool {
        let run = locked(&self.running).take();
        if let Some(run) = &run {
            locked(&run.wants).over = true;
            run.news.notify_all();
        }
        run.is_some()
    }
}
impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        locked(&self.source)
            .clone()
            .ok_or_else(|| MF_E_SHUTDOWN.into())
    }
    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.GetMediaSource()?;
        Ok(self.descriptor.clone())
    }
    fn RequestSample(&self, token: Ref<'_, IUnknown>) -> Result<()> {
        self.GetMediaSource()?;
        let running = locked(&self.running);
        let run = running.as_ref().ok_or(MF_E_MEDIA_SOURCE_WRONGSTATE)?;
        let token = token.as_ref().map(|token| Shared(token.clone()));
        locked(&run.wants).tokens.push_back(token);
        run.news.notify_all();
        Ok(())
    }
}
impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, state: MF_STREAM_STATE) -> Result<()> {
        self.GetMediaSource()?;
        match state {
            MF_STREAM_STATE_RUNNING => self.run(),
            MF_STREAM_STATE_STOPPED => {
                self.rest();
            }
            MF_STREAM_STATE_PAUSED => return Err(MF_E_INVALID_STATE_TRANSITION.into()),
            _ => return Err(E_INVALIDARG.into()),
        }
        Ok(())
    }
    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        self.GetMediaSource()?;
        Ok(match *locked(&self.running) {
            Some(_) => MF_STREAM_STATE_RUNNING,
            None => MF_STREAM_STATE_STOPPED,
        })
    }
}

/// An object that is used on another thread.
struct Shared<T>(T);
// SAFETY: Media Foundation calls these objects on threads of its own as well, and the thread that
// gets one joins the apartment for all threads.
unsafe impl<T: Interface> Send for Shared<T> {}

/// From start to stop.
#[derive(Default)]
struct Run {
    wants: Mutex<Wants>,
    news: Condvar,
    /// The last picture from NEXUS.
    picture: Mutex<Option<Vec<u8>>>,
}
#[derive(Default)]
struct Wants {
    /// One for each picture that Windows asked for, to be handed back with it.
    tokens: VecDeque<Option<Shared<IUnknown>>>,
    over: bool,
}

impl Run {
    fn over(&self) -> bool {
        locked(&self.wants).over
    }

    /// Takes pictures from NEXUS while it gives any. It repeats the last one, so this never
    /// waits for long.
    fn receive(&self) {
        while !self.over() {
            if let Ok(mut pipe) = open() {
                let mut next = vec![0; PICTURE];
                while !self.over() && pipe.read_exact(&mut next).is_ok() {
                    let mut last = locked(&self.picture);
                    std::mem::swap(last.get_or_insert_with(|| vec![0; PICTURE]), &mut next);
                }
                *locked(&self.picture) = None;
            }
            sleep(LOOK);
        }
    }

    fn serve(&self, events: Shared<IMFMediaEventQueue>) {
        // SAFETY: undone at the end of the same thread, if it worked.
        let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let dark = dark();
        let mut due = Instant::now();
        while let Some(token) = self.next() {
            sleep(due.saturating_duration_since(Instant::now()));
            due = Instant::now().max(due) + PACE;
            let made = {
                let picture = locked(&self.picture);
                sample(picture.as_ref().unwrap_or(&dark), token)
            };
            if self.over() {
                break;
            }
            let given = made.and_then(|sample| hand(&events.0, MEMediaSample, &sample.cast()?));
            if given.is_err() {
                // Shut down, or out of memory.
                break;
            }
        }
        // Before leaving the apartment.
        locked(&self.wants).tokens.clear();
        drop(events);
        if joined {
            // SAFETY: see above.
            unsafe { CoUninitialize() };
        }
    }
    fn next(&self) -> Option<Option<Shared<IUnknown>>> {
        let mut wants = locked(&self.wants);
        loop {
            if wants.over {
                return None;
            }
            if let Some(token) = wants.tokens.pop_front() {
                return Some(token);
            }
            wants = self
                .news
                .wait(wants)
                .unwrap_or_else(|error| error.into_inner());
        }
    }
}

/// Whoever offers the pipe must not be able to act as the service that opens it.
fn open() -> std::io::Result<File> {
    const ANONYMOUS: u32 = 0;
    OpenOptions::new()
        .read(true)
        .security_qos_flags(ANONYMOUS)
        .open(PIPE)
}

fn sample(picture: &[u8], token: Option<Shared<IUnknown>>) -> Result<IMFSample> {
    // SAFETY: valid objects. The picture is as large as the buffer for one of this size.
    unsafe {
        let (width, height) = (WIDTH as u32, HEIGHT as u32);
        let buffer = MFCreate2DMediaBuffer(width, height, MFVideoFormat_NV12.data1, false)?;
        buffer.cast::<IMF2DBuffer>()?.ContiguousCopyFrom(picture)?;
        buffer.SetCurrentLength(PICTURE as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(MFGetSystemTime())?;
        sample.SetSampleDuration(10_000_000 / i64::from(RATE))?;
        if let Some(token) = token {
            sample.SetUnknown(&MFSampleExtension_Token, &token.0)?;
        }
        Ok(sample)
    }
}
