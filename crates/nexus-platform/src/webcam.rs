//! The camera of another computer as a camera of this PC, which other programs can choose.
//! Windows 11 loads the library `nexus-webcam` for that, which an administrator has to allow
//! once. This side decodes the video and offers the pictures over a pipe.
use crate::win_screen::{bytes, kind, Media};
use nexus_control::Frame;
use nexus_webcam::{dark, fit::Picture, CLASS_NAME, PICTURE, PIPE};
use std::{
    ffi::OsStr,
    fs::File,
    io::Write,
    mem::ManuallyDrop,
    os::windows::{ffi::OsStrExt, io::FromRawHandle},
    path::{Path, PathBuf},
    sync::{mpsc::Receiver, Arc, Condvar, Mutex, MutexGuard, OnceLock},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Interface, Result as Done, HRESULT, PCWSTR},
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND,
        ERROR_PIPE_CONNECTED, ERROR_SUCCESS, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        MoveFileExW, FILE_FLAG_FIRST_PIPE_INSTANCE, MOVEFILE_DELAY_UNTIL_REBOOT,
        PIPE_ACCESS_OUTBOUND,
    },
    System::{
        Com::CoTaskMemFree,
        LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
        Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_WAIT},
        Registry::{
            RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ,
            RRF_RT_REG_SZ,
        },
        Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
    },
    UI::{
        Shell::{
            FOLDERID_ProgramFiles, SHGetKnownFolderPath, ShellExecuteExW, SEE_MASK_NOASYNC,
            SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_HIDE,
    },
};

/// NEXUS starts itself with one of these as administrator.
pub const INSTALL: &str = "--install-webcam";
pub const REMOVE: &str = "--remove-webcam";
/// The uninstaller starts it with this, not as administrator.
pub const FORGET: &str = "--forget-webcam";
/// Beside the program.
const LIBRARY: &str = "nexus_webcam.dll";
const NAME: PCWSTR = w!("NEXUS Camera");
/// More readers than the service of Windows ever has.
const READERS: u32 = 8;
/// The last picture is repeated after this time, so that a reader never waits for long.
const REPEAT: Duration = Duration::from_millis(250);
/// The owner may do everything. The two users that camera services of Windows run as may read.
const WHO: &str = "D:P(A;;GA;;;OW)(A;;GR;;;LS)(A;;GR;;;SY)";

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
fn locked<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(|error| error.into_inner())
}

type Create = unsafe extern "system" fn(
    MFVirtualCameraType,
    MFVirtualCameraLifetime,
    MFVirtualCameraAccess,
    PCWSTR,
    PCWSTR,
    *const windows::core::GUID,
    u32,
    *mut *mut std::ffi::c_void,
) -> HRESULT;

/// Only Windows 11 has it. NEXUS would not even start on Windows 10 if it named the function.
fn create() -> Option<Create> {
    // SAFETY: the library is one of Windows and stays loaded, and the type of the function is
    // the one that Windows documents.
    unsafe {
        let library = LoadLibraryExW(
            w!("mfsensorgroup.dll").0,
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if library.is_null() {
            return None;
        }
        let found = GetProcAddress(library, c"MFCreateVirtualCamera".as_ptr().cast())?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Create,
        >(found))
    }
}

/// Whether this Windows can offer cameras that are none.
pub fn supported() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| create().is_some())
}

/// On until dropped.
pub struct Webcam(#[allow(dead_code)] Offer);

impl Webcam {
    /// Shows what comes through `frames` until that is closed, and calls `ready` once programs
    /// can choose the camera. Waits all the time, so it needs a thread of its own.
    pub fn run(frames: &Receiver<Frame>, ready: impl FnOnce()) -> Result<(), String> {
        let _media =
            Media::start().map_err(|error| format!("Windows has no video ready ({error})"))?;
        let offer = Offer::new().map_err(|error| format!("The webcam is in use ({error})."))?;
        let _camera = Camera::start()?;
        ready();
        let mut decoder = None;
        while let Ok(frame) = frames.recv() {
            if frame.key && decoder.is_none() {
                let made = Decoder::new();
                decoder = Some(made.map_err(|error| {
                    format!("Windows cannot decode the camera of the other computer ({error}).")
                })?);
            }
            let Some(now) = &mut decoder else { continue };
            match now.decode(&frame.data) {
                Ok(pictures) => pictures.into_iter().for_each(|one| offer.show(one)),
                // The next whole picture begins anew.
                Err(_) => decoder = None,
            }
        }
        Ok(())
    }
}

struct Camera(IMFVirtualCamera);
impl Camera {
    fn start() -> Result<Self, String> {
        let create = create().ok_or("This needs Windows 11.")?;
        let class = wide(CLASS_NAME);
        let mut made = std::ptr::null_mut();
        // SAFETY: the texts end with zero and stay until the call returns. The result is taken
        // over once.
        let camera = unsafe {
            create(
                MFVirtualCameraType_SoftwareCameraSource,
                // It goes away with NEXUS, even if that crashes.
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                NAME,
                PCWSTR(class.as_ptr()),
                std::ptr::null(),
                0,
                &mut made,
            )
            .ok()
            .and_then(|()| {
                if made.is_null() {
                    return Err(Error::empty());
                }
                Ok(Self(IMFVirtualCamera::from_raw(made)))
            })
        };
        const DENIED: HRESULT = HRESULT(0x8007_0005_u32 as i32);
        camera
            // SAFETY: a valid object.
            .and_then(|camera| unsafe { camera.0.Start(None) }.map(|()| camera))
            .map_err(|error| match error.code() {
                DENIED => "Windows blocks cameras. Turn on camera access in Settings › Privacy & \
                    security › Camera, then try again."
                    .to_owned(),
                _ => format!("Windows did not start the webcam ({error})."),
            })
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: a valid object. Without `Remove` it would stay until NEXUS ends.
        unsafe {
            let _ = self.0.Remove();
            let _ = self.0.Shutdown();
        }
    }
}

/// The pipe that the service of Windows reads from.
struct Offer {
    shown: Arc<Shown>,
    door: Option<std::thread::JoinHandle<()>>,
}
struct Shown {
    last: Mutex<Last>,
    news: Condvar,
}
struct Last {
    number: u64,
    picture: Arc<Vec<u8>>,
    over: bool,
}

impl Offer {
    fn new() -> std::io::Result<Self> {
        let first = instance(true)?;
        let shown = Arc::new(Shown {
            last: Mutex::new(Last {
                number: 0,
                picture: Arc::new(dark()),
                over: false,
            }),
            news: Condvar::new(),
        });
        let keep = shown.clone();
        let door = std::thread::spawn(move || {
            let mut next = Some(first);
            while !locked(&keep.last).over {
                let Some(pipe) = next.take().or_else(|| instance(false).ok()) else {
                    // As many readers as there may be.
                    sleep(REPEAT);
                    continue;
                };
                if connected(&pipe) && !locked(&keep.last).over {
                    let shown = keep.clone();
                    std::thread::spawn(move || shown.write(pipe));
                }
            }
        });
        Ok(Self {
            shown,
            door: Some(door),
        })
    }
    fn show(&self, picture: Vec<u8>) {
        debug_assert_eq!(picture.len(), PICTURE);
        let mut last = locked(&self.shown.last);
        last.number += 1;
        last.picture = Arc::new(picture);
        self.shown.news.notify_all();
    }
}
impl Drop for Offer {
    fn drop(&mut self) {
        locked(&self.shown.last).over = true;
        self.shown.news.notify_all();
        let Some(door) = self.door.take() else { return };
        // It waits for a reader, so be one. The pipe must be free again before the next start.
        while !door.is_finished() {
            let _ = File::open(PIPE);
            sleep(Duration::from_millis(10));
        }
        let _ = door.join();
        // The writers have been told as well. One whose reader hangs is not waited for.
        for _ in 0..100 {
            if Arc::strong_count(&self.shown) == 1 {
                break;
            }
            sleep(Duration::from_millis(10));
        }
    }
}
impl Shown {
    /// Leaves out pictures for a reader that is slow. Ends with the reader.
    fn write(&self, mut pipe: File) {
        let mut number = u64::MAX;
        loop {
            let picture = {
                let last = locked(&self.last);
                let same = |last: &mut Last| !last.over && last.number == number;
                let (last, _) = self
                    .news
                    .wait_timeout_while(last, REPEAT, same)
                    .unwrap_or_else(|error| error.into_inner());
                if last.over {
                    return;
                }
                number = last.number;
                last.picture.clone()
            };
            if pipe.write_all(&picture).is_err() {
                return;
            }
        }
    }
}

/// One end of the pipe. The first one makes sure that nobody else has the name.
fn instance(first: bool) -> std::io::Result<File> {
    let who = wide(WHO);
    let mut allowed = std::ptr::null_mut();
    // SAFETY: the text ends with zero. Windows makes the description, which is freed once after
    // its only use, and the handle belongs to the file from then on.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            who.as_ptr(),
            SDDL_REVISION_1,
            &mut allowed,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let about = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: allowed,
            bInheritHandle: 0,
        };
        let only = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        let pipe = CreateNamedPipeW(
            wide(PIPE).as_ptr(),
            PIPE_ACCESS_OUTBOUND | only,
            PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            READERS,
            PICTURE as u32,
            0,
            0,
            &about,
        );
        let error = std::io::Error::last_os_error();
        LocalFree(allowed);
        if pipe == INVALID_HANDLE_VALUE {
            return Err(error);
        }
        Ok(File::from_raw_handle(pipe.cast()))
    }
}
/// Waits for a reader.
fn connected(pipe: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: a valid handle, used without overlapping.
    unsafe {
        ConnectNamedPipe(pipe.as_raw_handle().cast(), std::ptr::null_mut()) != 0
            || GetLastError() == ERROR_PIPE_CONNECTED
    }
}

/// H.264 to pictures for the camera, in software.
struct Decoder {
    decoder: IMFTransform,
    form: Option<Form>,
    begun: Instant,
}
/// How the decoder lays a picture out.
struct Form {
    room: u32,
    own: bool,
    width: usize,
    height: usize,
    stride: usize,
    rows: usize,
}

impl Decoder {
    fn new() -> Done<Self> {
        // SAFETY: the class makes such objects. Plain values of the types that Windows documents.
        unsafe {
            let decoder: IMFTransform =
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            // Otherwise it keeps pictures back.
            decoder.GetAttributes()?.SetUINT32(&MF_LOW_LATENCY, 1)?;
            // It finds the true size in the video.
            decoder.SetInputType(0, &kind(&MFVideoFormat_H264, (1280, 720))?, 0)?;
            let mut made = Self {
                decoder,
                form: None,
                begun: Instant::now(),
            };
            made.choose()?;
            let _ = made
                .decoder
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            made.decoder
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(made)
        }
    }

    /// Asks for NV12, and reads how large the pictures are now.
    fn choose(&mut self) -> Done<()> {
        // SAFETY: valid objects, and a place as large as the call is told.
        unsafe {
            for index in 0.. {
                // An error when there are no more.
                let form = self.decoder.GetOutputAvailableType(0, index)?;
                if form.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                self.decoder.SetOutputType(0, &form, 0)?;
                let size = form.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let (coded, rows) = ((size >> 32) as usize, size as u32 as usize);
                let stride = form
                    .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                    .map_or(coded, |stride| (stride as i32).unsigned_abs() as usize);
                let (mut width, mut height) = (coded, rows);
                // The part that is meant to be seen. The rest fills up blocks of 16.
                let mut area = [0u8; 16];
                if form
                    .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None)
                    .is_ok()
                {
                    let number =
                        |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|next| area[at + next]));
                    let (wide, high) = (number(8) as usize, number(12) as usize);
                    if wide > 0 && high > 0 {
                        (width, height) = (wide.min(coded), high.min(rows));
                    }
                }
                let about = self.decoder.GetOutputStreamInfo(0)?;
                self.form = Some(Form {
                    room: about.cbSize.max((stride * rows * 3 / 2) as u32),
                    own: about.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
                    width,
                    height,
                    stride,
                    rows,
                });
                return Ok(());
            }
        }
        Err(Error::empty())
    }

    fn decode(&mut self, video: &[u8]) -> Done<Vec<Vec<u8>>> {
        // SAFETY: the buffer is as large as the video, and let go of before it is used.
        unsafe {
            let buffer = MFCreateMemoryBuffer(video.len() as u32)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            to.copy_from_nonoverlapping(video.as_ptr(), video.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(video.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.begun.elapsed().as_nanos() as i64 / 100)?;
            self.decoder.ProcessInput(0, &sample, 0)?;
        }
        let mut pictures = Vec::new();
        while let Some(picture) = self.take()? {
            pictures.push(picture);
        }
        Ok(pictures)
    }

    fn take(&mut self) -> Done<Option<Vec<u8>>> {
        loop {
            let form = self.form.as_ref().ok_or_else(Error::empty)?;
            // SAFETY: valid objects. What the decoder puts into `out` is taken over once.
            let (result, sample) = unsafe {
                let mut sample = None;
                if !form.own {
                    let room = MFCreateSample()?;
                    room.AddBuffer(&MFCreateMemoryBuffer(form.room)?)?;
                    sample = Some(room);
                }
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(sample),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.decoder.ProcessOutput(0, &mut out, &mut status);
                let [out] = out;
                drop(ManuallyDrop::into_inner(out.pEvents));
                (result, ManuallyDrop::into_inner(out.pSample))
            };
            match result {
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.choose()?,
                Err(error) => return Err(error),
                Ok(()) => {
                    let data = bytes(&sample.ok_or_else(Error::empty)?)?;
                    let picture = Picture {
                        data: &data,
                        width: form.width,
                        height: form.height,
                        stride: form.stride,
                        rows: form.rows,
                    };
                    return picture.fitted().map(Some).ok_or_else(Error::empty);
                }
            }
        }
    }
}

/// Where Windows looks for the library of a class.
fn key() -> String {
    format!(r"SOFTWARE\Classes\CLSID\{CLASS_NAME}")
}

/// A place that only administrators can change, because a service loads what is there.
fn folder() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = std::ptr::null_mut();
    // SAFETY: Windows makes a text that ends with zero, which is copied and then freed once.
    unsafe {
        let result =
            SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut path);
        let found = (result == 0 && !path.is_null())
            .then(|| std::ffi::OsString::from_wide(PCWSTR(path).as_wide()));
        CoTaskMemFree(path.cast());
        let found = found.ok_or("Windows does not say where programs are.")?;
        Ok(PathBuf::from(found).join("NEXUS"))
    }
}

/// The library beside this program, and where it belongs. Each version has a name of its own,
/// since the service may still use the one before.
fn library() -> Result<(Vec<u8>, PathBuf), String> {
    let here = std::env::current_exe().map_err(|error| error.to_string())?;
    let data = std::fs::read(here.with_file_name(LIBRARY))
        .map_err(|error| format!("A part of NEXUS is missing. Install it again. ({error})"))?;
    // FNV-1a. It only tells versions apart.
    let hash = data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let place = folder()?.join(format!("webcam-{hash:016x}.dll"));
    Ok((data, place))
}

/// The library that Windows knows, with what else is in the buffer after its zero.
fn registered() -> Option<[u16; 1024]> {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    // SAFETY: the texts end with zero, and the place is as large as `size` says.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key() + r"\InprocServer32").as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (result == ERROR_SUCCESS).then_some(value)
}

/// Whether Windows knows the library of this version.
pub fn installed() -> bool {
    let Ok((_, place)) = library() else {
        return false;
    };
    registered().is_some_and(|value| value.starts_with(&wide(&place))) && place.is_file()
}

/// Runs in the NEXUS that Windows started as administrator.
pub fn install() -> Result<(), String> {
    let (data, place) = library()?;
    let folder = place.parent().ok_or("There is no folder for it.")?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    // It may be there, in use, and then it is the same. Anything else is an error.
    if std::fs::read(&place).ok().as_ref() != Some(&data) {
        std::fs::write(&place, &data).map_err(|error| error.to_string())?;
    }
    let inner = key() + r"\InprocServer32";
    set(&key(), None, "NEXUS Camera")?;
    set(&inner, Some("ThreadingModel"), "Both")?;
    set(&inner, None, &place)?;
    clean(folder, Some(&place));
    Ok(())
}
/// Also as administrator.
pub fn remove() -> Result<(), String> {
    // SAFETY: the text ends with zero.
    match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(key()).as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => {}
        code => return Err(std::io::Error::from_raw_os_error(code as i32).to_string()),
    }
    let folder = folder()?;
    clean(&folder, None);
    // Stays if there is something else in it.
    if folder.exists() && std::fs::remove_dir(&folder).is_err() {
        delete_later(&folder);
    }
    Ok(())
}
/// For the uninstaller. Asks for an administrator only if there is something to remove.
pub fn forget() -> Result<(), String> {
    match registered() {
        Some(_) => as_administrator(REMOVE),
        None => Ok(()),
    }
}
/// When Windows starts the next time, and a folder only if it is empty then.
fn delete_later(path: &Path) {
    // SAFETY: the text ends with zero, and no new place means that it is deleted.
    unsafe {
        MoveFileExW(
            wide(path).as_ptr(),
            std::ptr::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };
}

fn set(key: &str, name: Option<&str>, value: impl AsRef<OsStr>) -> Result<(), String> {
    let (key, name, value) = (wide(key), name.map(wide), wide(value));
    // SAFETY: the texts end with zero, and the size is that of the value.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
            REG_SZ,
            value.as_ptr().cast(),
            size_of_val(value.as_slice()) as u32,
        )
    };
    match result {
        ERROR_SUCCESS => Ok(()),
        code => Err(std::io::Error::from_raw_os_error(code as i32).to_string()),
    }
}

/// Deletes the libraries of other versions. One that is in use stays until Windows starts anew.
fn clean(folder: &Path, keep: Option<&Path>) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with("webcam-") && name.ends_with(".dll");
        if ours && Some(file.path().as_path()) != keep && std::fs::remove_file(file.path()).is_err()
        {
            delete_later(&file.path());
        }
    }
}

/// Starts this program with `what` as administrator, for which Windows asks the user, and waits.
pub fn as_administrator(what: &str) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let (program, what) = (wide(program), wide(what));
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas").0,
        lpFile: program.as_ptr(),
        lpParameters: what.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: the texts end with zero and stay until the call returns. The handle is closed once.
    let code = unsafe {
        if ShellExecuteExW(&mut about) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => "The webcam needs this permission once.".to_owned(),
                code => std::io::Error::from_raw_os_error(code as i32).to_string(),
            });
        }
        if about.hProcess.is_null() {
            return Err("Windows did not start the setup.".into());
        }
        let mut code = 1;
        WaitForSingleObject(about.hProcess, INFINITE);
        GetExitCodeProcess(about.hProcess, &mut code);
        CloseHandle(about.hProcess);
        code
    };
    match code {
        0 => Ok(()),
        _ => Err("The webcam could not be set up.".into()),
    }
}

#[cfg(test)]
mod tests {
    //! Pictures here are drawn. No camera is turned on.
    use super::*;
    use crate::win_screen::Encoder;
    use nexus_webcam::{DllGetClassObject, CLASS, HEIGHT, WIDTH};
    use windows::{
        core::GUID,
        Win32::System::Com::{
            IClassFactory,
            StructuredStorage::{PropVariantToStringAlloc, PROPVARIANT},
        },
    };

    fn plain(light: u8) -> Vec<u8> {
        let mut picture = vec![light; WIDTH * HEIGHT];
        picture.resize(PICTURE, 128);
        picture
    }

    #[test]
    fn video_becomes_pictures_at_once() {
        let _media = Media::start().unwrap();
        // Not a multiple of 16, so the decoder adds rows, and narrower than the camera.
        let (width, height) = (640, 360);
        let mut encoder = Encoder::software((width, height)).unwrap();
        let mut decoder = Decoder::new().unwrap();
        for index in 0..20u8 {
            let light = 60 + index * 8;
            let size = (width * height) as usize;
            let mut picture = vec![light; size];
            picture.resize(size * 3 / 2, 128);
            for frame in encoder.encode_memory(&picture).unwrap() {
                let pictures = decoder.decode(&frame.data).unwrap();
                assert_eq!(pictures.len(), 1, "picture {index} is held back");
                assert_eq!(pictures[0].len(), PICTURE);
                for at in [0, WIDTH - 1, WIDTH * 360 + 640, WIDTH * HEIGHT - 1] {
                    let got = pictures[0][at];
                    assert!(got.abs_diff(light) < 8, "{got} for {light} at {at}");
                }
            }
        }
        assert!(decoder.decode(&[1, 2, 3]).is_ok_and(|all| all.is_empty()));
    }

    /// Reads until a picture of this brightness comes.
    fn see(source: &IMFMediaSource, light: u8) {
        // SAFETY: valid objects throughout.
        unsafe {
            let reader = MFCreateSourceReaderFromMediaSource(source, None).unwrap();
            let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let begun = Instant::now();
            let mut count = 0;
            loop {
                let (mut flags, mut sample) = (0, None);
                reader
                    .ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .unwrap();
                assert_eq!(flags & MF_SOURCE_READERF_ERROR.0 as u32, 0);
                if let Some(sample) = sample {
                    count += 1;
                    let picture = bytes(&sample).unwrap();
                    assert_eq!(picture.len(), PICTURE);
                    if picture[WIDTH * 100 + 100] == light {
                        break;
                    }
                }
                assert!(
                    begun.elapsed() < Duration::from_secs(10),
                    "{count} pictures"
                );
            }
        }
    }

    /// There is only one pipe.
    static ONE: Mutex<()> = Mutex::new(());

    /// The camera that Windows would load, but here.
    fn source() -> IMFMediaSource {
        let class = GUID::from_u128(CLASS);
        // SAFETY: valid objects and places throughout.
        unsafe {
            let mut factory = std::ptr::null_mut();
            DllGetClassObject(&class, &IClassFactory::IID, &mut factory)
                .ok()
                .unwrap();
            let factory = IClassFactory::from_raw(factory);
            let activate: IMFActivate = factory.CreateInstance(None).unwrap();
            assert_eq!(
                activate.GetGUID(&MFT_TRANSFORM_CLSID_Attribute).unwrap(),
                class
            );
            activate.SetUINT32(&MF_LOW_LATENCY, 7).unwrap();
            assert_eq!(activate.GetUINT32(&MF_LOW_LATENCY).unwrap(), 7);
            activate.ActivateObject::<IMFMediaSource>().unwrap()
        }
    }

    /// The camera of this PC goes the same way to another computer.
    #[test]
    fn what_a_camera_sees_becomes_video() {
        use crate::win_camera::{film, Reader};
        use std::sync::atomic::AtomicBool;
        let _one = locked(&ONE);
        let _media = Media::start().unwrap();
        let offer = Offer::new().unwrap();
        offer.show(plain(77));
        let source = source();
        let mut reader = Reader::new(&source).unwrap();
        let go = AtomicBool::new(false);
        let begun = Instant::now();
        loop {
            let picture = reader.next(&go).unwrap().unwrap();
            assert_eq!(picture.len(), PICTURE);
            if picture[WIDTH * 100 + 100].abs_diff(77) < 3 {
                break;
            }
            assert!(begun.elapsed() < Duration::from_secs(10));
        }
        let mut decoder = Decoder::new().unwrap();
        let (mut frames, mut wholes) = (0, Vec::new());
        film(&mut reader, &go, &mut |frame| {
            let frame = frame.unwrap();
            if frame.key {
                wholes.push(frames);
            }
            frames += 1;
            let pictures = decoder.decode(&frame.data).unwrap();
            assert!(pictures[0][WIDTH * 100 + 100].abs_diff(77) < 8);
            // Someone who begins to watch later gets a whole one soon.
            assert!(frames < 200, "{wholes:?}");
            wholes.len() < 3
        })
        .unwrap();
        println!("whole pictures: {wholes:?}");
        assert!(wholes[0] == 0 && wholes[1] <= 100, "{wholes:?}");
        assert!(reader.next(&AtomicBool::new(true)).unwrap().is_none());
        drop(reader);
        // SAFETY: a valid object, which may be off already.
        let _ = unsafe { source.Shutdown() };
    }

    /// The service of Windows does the same with the library.
    #[test]
    fn a_program_sees_what_nexus_shows() {
        let _one = locked(&ONE);
        let _media = Media::start().unwrap();
        let source = source();
        let offer = Offer::new().unwrap();
        assert!(Offer::new().is_err(), "two at once");
        offer.show(plain(77));
        see(&source, 77);
        drop(offer);
        // The name is free again.
        drop(Offer::new().unwrap());
        // SAFETY: a valid object. The reader has shut it down already.
        assert!(unsafe { source.CreatePresentationDescriptor() }.is_err());
    }

    /// Changes this PC and needs an administrator and Windows 11, so it only runs when asked:
    /// `cargo build -p nexus-webcam`, then
    /// `cargo test -p nexus-platform the_webcam_of_windows -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_webcam_of_windows_shows_it() {
        let _media = Media::start().unwrap();
        // The library lies beside the folder of the tests.
        let here = std::env::current_exe().unwrap();
        let built = here
            .ancestors()
            .map(|place| place.join(LIBRARY))
            .find(|place| place.is_file())
            .expect("build nexus-webcam first");
        let beside = here.with_file_name(LIBRARY);
        if built != beside {
            std::fs::copy(built, beside).unwrap();
        }
        install().unwrap();
        assert!(installed());
        let offer = Offer::new().unwrap();
        offer.show(plain(77));
        let camera = Camera::start().unwrap();
        // SAFETY: valid objects, and a list that Windows made is taken over once.
        unsafe {
            let mut about = None;
            MFCreateAttributes(&mut about, 1).unwrap();
            let about = about.unwrap();
            about
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .unwrap();
            let (mut list, mut count) = (std::ptr::null_mut(), 0);
            MFEnumDeviceSources(&about, &mut list, &mut count).unwrap();
            let mut found = None;
            for index in 0..count as usize {
                let device = list.add(index).read().unwrap();
                let mut name = PROPVARIANT::default();
                device
                    .GetItem(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, Some(&mut name))
                    .unwrap();
                let name = PropVariantToStringAlloc(&name)
                    .unwrap()
                    .to_string()
                    .unwrap();
                println!("camera: {name}");
                if name.starts_with("NEXUS") {
                    found = Some(device);
                }
            }
            let source: IMFMediaSource = found.unwrap().ActivateObject().unwrap();
            see(&source, 77);
        }
        drop(camera);
        drop(offer);
        remove().unwrap();
        assert!(!installed() && registered().is_none());
    }
}
