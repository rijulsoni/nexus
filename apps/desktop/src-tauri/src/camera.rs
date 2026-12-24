//! The camera of this computer on another one, and the other way round. Only someone at the
//! computer with the camera can turn it on. Nothing is kept beyond the last two seconds.
//! On Windows 11, and on a Mac with the virtual camera of OBS, other programs can use the camera
//! that arrives as their webcam.
use crate::{App, Reply};
use nexus_control::Frame;
use nexus_transport::{camera::Arrived, control::Connection};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn, ipc::Response, AppHandle, Manager, State};
use tokio::sync::{mpsc, oneshot, Notify};

/// More pictures than between two whole ones. Beyond that something is wrong.
const MOST: usize = 600;
/// The same in bytes, far more than two seconds of any camera.
const MOST_DATA: usize = 32 * 1024 * 1024;
const QUIET: Duration = Duration::from_secs(2);
/// Pictures that may wait for the webcam, a third of a second.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const ROOM: usize = 10;

#[derive(Default)]
pub struct Camera {
    state: Mutex<Now>,
    /// Something new for the page that shows the camera of the other computer.
    news: Notify,
}
#[derive(Default)]
struct Now {
    last: u64,
    outgoing: Option<Outgoing>,
    incoming: Option<Incoming>,
    webcam: Option<Webcam>,
    /// Why the camera went off by itself.
    note: Option<Note>,
}
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Outgoing {
    id: u64,
    peer: String,
    /// With the reason, if it was not the user here.
    stop: oneshot::Sender<Option<&'static str>>,
}
/// The camera of the other computer, for programs on this one.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Webcam {
    id: u64,
    /// Programs can choose it. Before that the system is still getting it ready.
    ready: bool,
    /// Ends it when dropped. It is gone from here once the system has let go of it.
    stop: Option<oneshot::Sender<()>>,
}
struct Incoming {
    peer: String,
    /// The connection that it comes over.
    from: usize,
    /// Everything since the last whole picture, each with its number.
    pictures: VecDeque<(u64, Frame)>,
    /// When the user turned it away, or the last picture that came after that.
    declined: Option<Instant>,
}
#[derive(Clone, Serialize)]
struct Note {
    peer: String,
    text: String,
}
#[derive(Serialize)]
pub struct View {
    /// Whether this system can share its camera.
    supported: bool,
    outgoing: Option<String>,
    incoming: Option<String>,
    /// Whether this system can offer the incoming camera to other programs.
    webcam_supported: bool,
    webcam: bool,
    /// What it is called there.
    webcam_name: &'static str,
    note: Option<Note>,
}

impl Incoming {
    /// The pictures from number `next` on, or from the last whole one if those are gone.
    fn since(&self, next: u64) -> impl Iterator<Item = &(u64, Frame)> {
        let first = self.pictures.front().map_or(0, |picture| picture.0);
        let from = if next < first { first } else { next };
        self.pictures.iter().filter(move |(at, _)| *at >= from)
    }
}

impl Camera {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
    /// Takes the next picture from a computer. False when nobody here wants it.
    fn arrived(&self, peer: &str, from: usize, picture: Frame) -> bool {
        let mut now = self.now();
        // Some are still on their way after a no. Once those are through, it is a new offer.
        let quiet = |at: Instant| at.elapsed() > QUIET;
        now.incoming
            .take_if(|now| now.from == from && now.declined.is_some_and(quiet));
        if now.incoming.is_none() {
            now.note = None;
            now.incoming = Some(Incoming {
                peer: peer.to_owned(),
                from,
                pictures: VecDeque::new(),
                declined: None,
            });
        }
        now.last += 1;
        let number = now.last;
        let Some(incoming) = now.incoming.as_mut().filter(|now| now.from == from) else {
            // One camera at a time.
            return false;
        };
        if let Some(at) = &mut incoming.declined {
            *at = Instant::now();
            return false;
        }
        let data: usize = incoming
            .pictures
            .iter()
            .map(|(_, one)| one.data.len())
            .sum();
        let full = incoming.pictures.len() >= MOST || data + picture.data.len() > MOST_DATA;
        if picture.key || full {
            incoming.pictures.clear();
        }
        if picture.key || !incoming.pictures.is_empty() {
            incoming.pictures.push_back((number, picture));
        }
        self.news.notify_waiters();
        true
    }
    fn over(&self, from: usize) {
        self.now()
            .incoming
            .take_if(|incoming| incoming.from == from);
        self.news.notify_waiters();
    }
    /// The pictures from number `next` on. The message begins with the number to ask for after
    /// them, in eight bytes. Absent without news.
    fn message(&self, next: u64) -> Option<Vec<u8>> {
        let now = self.now();
        let Some(incoming) = now.incoming.as_ref().filter(|now| now.declined.is_none()) else {
            return Some(Vec::new());
        };
        let last = incoming.pictures.back()?.0;
        if last < next {
            return None;
        }
        let mut message = (last + 1).to_be_bytes().to_vec();
        for (_, frame) in incoming.since(next) {
            message.push(frame.key.into());
            message.extend((frame.data.len() as u32).to_be_bytes());
            message.extend(&frame.data);
        }
        Some(message)
    }
    /// Gives every picture until the camera is off. If they are not taken in time it leaves out
    /// all up to the next whole one, since those between need the ones before.
    #[cfg_attr(not(any(target_os = "macos", windows, test)), allow(dead_code))]
    async fn feed(&self, give: &std::sync::mpsc::SyncSender<Frame>) {
        use std::sync::mpsc::TrySendError;
        let (mut next, mut whole) = (0, true);
        loop {
            let news = self.news.notified();
            tokio::pin!(news);
            news.as_mut().enable();
            {
                let now = self.now();
                let incoming = now.incoming.as_ref();
                let Some(incoming) = incoming.filter(|now| now.declined.is_none()) else {
                    return;
                };
                for (at, frame) in incoming.since(next) {
                    next = at + 1;
                    if whole && !frame.key {
                        continue;
                    }
                    match give.try_send(frame.clone()) {
                        Ok(()) => whole = false,
                        Err(TrySendError::Full(_)) => whole = true,
                        Err(TrySendError::Disconnected(_)) => return,
                    }
                }
            }
            news.await;
        }
    }
}

#[tauri::command]
pub fn camera_status(app: State<'_, App>) -> View {
    let now = app.camera.now();
    let incoming = now.incoming.as_ref().filter(|now| now.declined.is_none());
    View {
        supported: cfg!(any(target_os = "macos", windows)),
        outgoing: now.outgoing.as_ref().map(|now| now.peer.clone()),
        incoming: incoming.map(|now| now.peer.clone()),
        webcam_supported: WEBCAM(),
        webcam: now.webcam.as_ref().is_some_and(|now| now.ready),
        webcam_name: WEBCAM_NAME,
        note: now.note.clone(),
    }
}

#[cfg(windows)]
const WEBCAM: fn() -> bool = nexus_platform::webcam::supported;
#[cfg(not(windows))]
const WEBCAM: fn() -> bool = || cfg!(target_os = "macos");
#[cfg(target_os = "macos")]
const WEBCAM_NAME: &str = nexus_platform::webcam::NAME;
#[cfg(not(target_os = "macos"))]
const WEBCAM_NAME: &str = "NEXUS Camera";

#[cfg(not(any(target_os = "macos", windows)))]
#[tauri::command]
pub async fn camera_webcam(_: AppHandle, _: bool) -> Reply<bool> {
    Err("This works only on a Mac or a PC.".into())
}

/// Opens the page of OBS in the browser. NEXUS installs nothing.
#[tauri::command]
pub async fn camera_obs_page() -> Reply<()> {
    let page = "https://obsproject.com/download";
    let opened = std::process::Command::new("/usr/bin/open")
        .arg(page)
        .spawn();
    opened.map(drop).map_err(crate::text)
}

/// Whether there is something that can offer a camera to other programs. Otherwise sets it up,
/// if NEXUS can.
#[cfg(target_os = "macos")]
async fn prepare() -> Reply<bool> {
    let installed = tokio::task::spawn_blocking(nexus_platform::webcam::installed).await;
    if !installed.map_err(crate::text)? {
        return Ok(false);
    }
    // For macOS a camera is a camera, also one that only takes pictures.
    allowed().await.map(|()| true)
}
#[cfg(windows)]
async fn prepare() -> Reply<bool> {
    use nexus_platform::webcam;
    let set_up = || match webcam::installed() {
        true => Ok(()),
        false => webcam::as_administrator(webcam::INSTALL),
    };
    let done = tokio::task::spawn_blocking(set_up).await;
    done.map_err(crate::text)?.map(|()| true)
}

/// Offer the camera of the other computer to the programs here, or end that. The first time
/// Windows asks for an administrator. Returns once programs can choose it, or false when OBS is
/// missing on a Mac.
#[cfg(any(target_os = "macos", windows))]
#[tauri::command]
pub async fn camera_webcam(app: AppHandle, on: bool) -> Reply<bool> {
    use nexus_platform::webcam;
    if !on {
        let state = app.state::<App>();
        if let Some(webcam) = &mut state.camera.now().webcam {
            webcam.ready = false;
            webcam.stop = None;
        }
        for _ in 0..100 {
            if state.camera.now().webcam.is_none() {
                return Ok(true);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        return Err("The system has not let go of the webcam yet.".into());
    }
    let (stop, mut stopped) = oneshot::channel();
    let id = {
        let state = app.state::<App>();
        let mut now = state.camera.now();
        if now.webcam.is_some() {
            return Ok(true);
        }
        now.last += 1;
        let id = now.last;
        now.webcam = Some(Webcam {
            id,
            ready: false,
            stop: Some(stop),
        });
        id
    };
    let ready = prepare().await;
    if !matches!(ready, Ok(true)) {
        let state = app.state::<App>();
        state.camera.now().webcam.take_if(|now| now.id == id);
        return ready;
    }
    let (tell, told) = oneshot::channel();
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<App>();
        let camera = &state.camera;
        let mut tell = Some(tell);
        let result = {
            let (give, pictures) = std::sync::mpsc::sync_channel(ROOM);
            let feeder = handle.clone();
            spawn(async move {
                let camera = &feeder.state::<App>().camera;
                tokio::select! {
                    () = camera.feed(&give) => {}
                    _ = &mut stopped => {}
                }
                // `give` ends here, and the webcam with it.
            });
            webcam::Webcam::run(&pictures, || {
                if let Some(webcam) = camera.now().webcam.as_mut().filter(|now| now.id == id) {
                    webcam.ready = true;
                }
                if let Some(tell) = tell.take() {
                    let _ = tell.send(Ok(true));
                }
            })
        };
        camera.now().webcam.take_if(|now| now.id == id);
        if let Some(tell) = tell {
            let _ = tell.send(result.map(|()| true));
        } else if let Err(error) = result {
            eprintln!("webcam: {error}");
        }
    });
    told.await
        .unwrap_or_else(|_| Err("The webcam ended.".into()))
}

/// Pictures from number `next` on, once there are any. Nothing at all means that it is over.
#[tauri::command]
pub async fn camera_next(app: State<'_, App>, next: u64) -> Reply<Response> {
    loop {
        let news = app.camera.news.notified();
        tokio::pin!(news);
        // Before looking, so that nothing is missed in between.
        news.as_mut().enable();
        if let Some(message) = app.camera.message(next) {
            return Ok(Response::new(message));
        }
        news.await;
    }
}

/// Turn away the camera of the other computer.
#[tauri::command]
pub fn camera_decline(app: State<'_, App>) {
    if let Some(incoming) = &mut app.camera.now().incoming {
        incoming.declined = Some(Instant::now());
        incoming.pictures.clear();
    }
    app.camera.news.notify_waiters();
}

#[tauri::command]
pub fn camera_stop(app: State<'_, App>) {
    if let Some(outgoing) = app.camera.now().outgoing.take() {
        let _ = outgoing.stop.send(None);
    }
}

/// A camera of this computer.
#[derive(Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}
/// The cameras of this computer, the usual one first. Turns none on.
#[tauri::command]
pub async fn camera_list() -> Reply<Vec<Named>> {
    #[cfg(any(target_os = "macos", windows))]
    // Asking takes a moment, and on Windows it needs a thread that nothing else has set up.
    let all = std::thread::spawn(nexus_platform::cameras).join();
    #[cfg(not(any(target_os = "macos", windows)))]
    let all = Ok::<_, ()>(Vec::new());
    let all = all.map_err(|_| "The cameras could not be listed.")?;
    let named = |(id, name)| Named { id, name };
    Ok(all.into_iter().map(named).collect())
}

#[cfg(not(any(target_os = "macos", windows)))]
#[tauri::command]
pub async fn camera_start(_: AppHandle, _: String, _: Option<String>) -> Reply<()> {
    Err("Sharing the camera works only on a Mac or a PC.".into())
}

/// macOS asks the user once. Windows has a setting instead, and says no when the camera starts.
#[cfg(target_os = "macos")]
async fn allowed() -> Reply<()> {
    let (tell, told) = oneshot::channel();
    let tell = Mutex::new(Some(tell));
    nexus_platform::ask_for_camera(move |granted| {
        if let Some(tell) = tell.lock().unwrap().take() {
            let _ = tell.send(granted);
        }
    });
    if !told.await.unwrap_or(false) {
        let _ = crate::open_privacy("Privacy_Camera");
        return Err("Allow NEXUS to use the camera in System Settings, then try again.".into());
    }
    Ok(())
}

/// Turn a camera of this computer on for a connected one. Without `camera` it is the usual one.
#[cfg(any(target_os = "macos", windows))]
#[tauri::command]
pub async fn camera_start(
    app: AppHandle,
    fingerprint: String,
    camera: Option<String>,
) -> Reply<()> {
    #[cfg(target_os = "macos")]
    allowed().await?;
    let state = app.state::<App>();
    let connection = state
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let (stop, stopped) = oneshot::channel();
    let id = {
        let mut now = state.camera.now();
        if now.outgoing.is_some() {
            return Err("The camera is already on.".into());
        }
        now.last += 1;
        now.note = None;
        now.outgoing = Some(Outgoing {
            id: now.last,
            peer: fingerprint.clone(),
            stop,
        });
        now.last
    };
    let handle = app.clone();
    spawn(async move {
        let (give, frames) = mpsc::channel(1);
        let share = nexus_platform::CameraShare::start(camera, move |frame| {
            give.blocking_send(frame).is_ok()
        });
        let sending = nexus_transport::camera::send(&connection, frames);
        tokio::pin!(sending);
        let forbidden = async {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if nexus_transport::trust::get(&fingerprint).is_err() {
                    return "it is not trusted any more";
                }
                if nexus_platform::screen_locked() {
                    return "this computer was locked";
                }
            }
        };
        let why = tokio::select! {
            result = &mut sending => result.err(),
            why = forbidden => Some(why.to_owned()),
            why = stopped => why.ok().flatten().map(str::to_owned),
        };
        // The camera goes off now, and what is on its way ends with it.
        drop(share);
        let _ = tokio::time::timeout(Duration::from_secs(2), sending).await;
        let app = handle.state::<App>();
        let mut now = app.camera.now();
        now.outgoing.take_if(|outgoing| outgoing.id == id);
        now.note = why.map(|text| Note {
            peer: fingerprint,
            text,
        });
    });
    Ok(())
}

/// Reads the pictures of one connection in order. Returns where its streams go.
pub fn follow(
    handle: &AppHandle,
    peer: String,
    connection: Connection,
) -> mpsc::UnboundedSender<nexus_transport::camera::Stream> {
    let from = connection.stable_id();
    let handle = handle.clone();
    let (give, mut streams) = mpsc::unbounded_channel();
    spawn(async move {
        let app = handle.state::<App>();
        while let Some(stream) = streams.recv().await {
            match nexus_transport::camera::read(stream).await {
                Some(Arrived::Picture(picture)) => {
                    if !app.camera.arrived(&peer, from, picture) {
                        nexus_transport::camera::decline(&connection).await;
                    }
                }
                Some(Arrived::Over) => app.camera.over(from),
                Some(Arrived::Declined) => {
                    let ours = |outgoing: &mut Outgoing| outgoing.peer == peer;
                    if let Some(outgoing) = app.camera.now().outgoing.take_if(ours) {
                        let _ = outgoing.stop.send(Some("it was closed there"));
                    }
                }
                None => {}
            }
        }
        app.camera.over(from);
    });
    give
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(key: bool, byte: u8) -> Frame {
        Frame {
            key,
            data: vec![byte],
        }
    }

    #[test]
    fn a_page_begins_with_a_whole_picture_and_misses_none() {
        let camera = Camera::default();
        assert_eq!(camera.message(0), Some(vec![]));
        // It comes in the middle.
        assert!(camera.arrived("a", 1, picture(false, 9)));
        assert_eq!(camera.message(0), None);
        camera.arrived("a", 1, picture(true, 1));
        camera.arrived("a", 1, picture(false, 2));
        let all = [
            &[0, 0, 0, 0, 0, 0, 0, 4][..],
            &[1, 0, 0, 0, 1, 1],
            &[0, 0, 0, 0, 1, 2],
        ];
        assert_eq!(camera.message(0), Some(all.concat()));
        assert_eq!(camera.message(4), None);
        camera.arrived("a", 1, picture(false, 3));
        let one = [&[0, 0, 0, 0, 0, 0, 0, 5][..], &[0, 0, 0, 0, 1, 3]];
        assert_eq!(camera.message(4), Some(one.concat()));

        // Another computer has to wait, and cannot end this one.
        assert!(!camera.arrived("b", 2, picture(true, 7)));
        camera.over(2);
        assert_eq!(camera.now().incoming.as_ref().unwrap().peer, "a");
        camera.over(1);
        assert_eq!(camera.message(5), Some(vec![]));
        assert!(camera.arrived("b", 2, picture(true, 7)));
    }

    #[test]
    fn a_camera_cannot_fill_the_memory() {
        let camera = Camera::default();
        let large = |key| Frame {
            key,
            data: vec![0; MOST_DATA / 8],
        };
        camera.arrived("a", 1, large(true));
        for _ in 0..40 {
            camera.arrived("a", 1, large(false));
            let now = camera.now();
            assert!(now.incoming.as_ref().unwrap().pictures.len() <= 8);
        }
    }

    #[tokio::test]
    async fn a_webcam_that_is_slow_goes_on_with_a_whole_picture() {
        let camera = Camera::default();
        let (give, pictures) = std::sync::mpsc::sync_channel(2);
        let taken = || {
            pictures
                .try_iter()
                .map(|one: Frame| one.data[0])
                .collect::<Vec<_>>()
        };
        camera.arrived("a", 1, picture(true, 1));
        let feed = camera.feed(&give);
        tokio::pin!(feed);
        let mut more = async |list: &[(bool, u8)]| {
            for (key, byte) in list {
                camera.arrived("a", 1, picture(*key, *byte));
                let wait = Duration::from_millis(5);
                assert!(tokio::time::timeout(wait, &mut feed).await.is_err());
            }
        };
        // The third finds no room.
        more(&[(false, 2), (false, 3)]).await;
        assert_eq!(taken(), [1, 2]);
        more(&[(false, 4), (true, 5), (false, 6)]).await;
        assert_eq!(taken(), [5, 6]);
        camera.over(1);
        tokio::time::timeout(Duration::from_secs(1), feed)
            .await
            .unwrap();
    }
}
