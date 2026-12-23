//! The camera of this computer on another one, and the other way round. Only someone at the
//! computer with the camera can turn it on. Nothing is kept beyond the last two seconds.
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
const QUIET: Duration = Duration::from_secs(2);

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
    /// Why the camera went off by itself.
    note: Option<Note>,
}
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Outgoing {
    id: u64,
    peer: String,
    /// With the reason, if it was not the user here.
    stop: oneshot::Sender<Option<&'static str>>,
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
    note: Option<Note>,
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
        if picture.key || incoming.pictures.len() >= MOST {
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
    /// The pictures from number `next` on, or from the last whole one if those are gone. The
    /// message begins with the number to ask for after them, in eight bytes. Absent without news.
    fn message(&self, next: u64) -> Option<Vec<u8>> {
        let now = self.now();
        let Some(incoming) = now.incoming.as_ref().filter(|now| now.declined.is_none()) else {
            return Some(Vec::new());
        };
        let first = incoming.pictures.front()?.0;
        let last = incoming.pictures.back()?.0;
        if last < next {
            return None;
        }
        let from = if next < first { first } else { next };
        let mut message = (last + 1).to_be_bytes().to_vec();
        for (_, frame) in incoming.pictures.iter().filter(|(at, _)| *at >= from) {
            message.push(frame.key.into());
            message.extend((frame.data.len() as u32).to_be_bytes());
            message.extend(&frame.data);
        }
        Some(message)
    }
}

#[tauri::command]
pub fn camera_status(app: State<'_, App>) -> View {
    let now = app.camera.now();
    let incoming = now.incoming.as_ref().filter(|now| now.declined.is_none());
    View {
        supported: cfg!(target_os = "macos"),
        outgoing: now.outgoing.as_ref().map(|now| now.peer.clone()),
        incoming: incoming.map(|now| now.peer.clone()),
        note: now.note.clone(),
    }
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

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub async fn camera_start(_: AppHandle, _: String) -> Reply<()> {
    Err("Sharing the camera works only on a Mac.".into())
}

/// Turn the camera of this computer on for a connected one.
#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn camera_start(app: AppHandle, fingerprint: String) -> Reply<()> {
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
        let share =
            nexus_platform::CameraShare::start(move |frame| give.blocking_send(frame).is_ok());
        let sending = nexus_transport::camera::send(&connection, frames);
        tokio::pin!(sending);
        let forbidden = async {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if nexus_transport::trust::get(&fingerprint).is_err() {
                    return "it is not trusted any more";
                }
                if nexus_platform::screen_locked() {
                    return "this Mac was locked";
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
}
