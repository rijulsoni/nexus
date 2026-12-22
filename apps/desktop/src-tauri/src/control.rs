//! Using this computer's keyboard and mouse on another one, and letting another one use this.
//! One of the two at a time, and never without a yes from the person at the controlled one.
use crate::{split_permission, text, App, Reply};
use nexus_transport::control::Connection;
use serde::Serialize;
use tauri::{AppHandle, State};
use tokio::sync::oneshot;

#[derive(Default)]
pub struct Control {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    last: u64,
    asked: Option<Asked>,
    hosted: Option<Hosted>,
    outgoing: Option<Outgoing>,
    /// How the last use of another computer ended.
    note: Option<Note>,
}

/// Another computer waits for an answer. Its number keeps a late yes from reaching the next one.
struct Asked {
    id: u64,
    peer: String,
    answer: oneshot::Sender<bool>,
}
struct Hosted {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    id: u64,
    peer: String,
    stop: oneshot::Sender<()>,
}
struct Outgoing {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    id: u64,
    peer: String,
    driving: bool,
    stop: oneshot::Sender<()>,
}
#[derive(Clone, Serialize)]
struct Note {
    peer: String,
    text: String,
}

#[derive(Serialize)]
struct Question {
    id: u64,
    peer: String,
}
#[derive(Serialize)]
struct Target {
    peer: String,
    driving: bool,
}
#[derive(Serialize)]
pub struct View {
    /// Whether this system can control and be controlled yet.
    supported: bool,
    asked: Option<Question>,
    /// The computer that controls this one.
    hosted: Option<String>,
    outgoing: Option<Target>,
    note: Option<Note>,
}

impl Control {
    fn view(&self) -> View {
        View {
            supported: cfg!(any(target_os = "macos", windows)),
            asked: self.asked.as_ref().map(|asked| Question {
                id: asked.id,
                peer: asked.peer.clone(),
            }),
            hosted: self.hosted.as_ref().map(|hosted| hosted.peer.clone()),
            outgoing: self.outgoing.as_ref().map(|outgoing| Target {
                peer: outgoing.peer.clone(),
                driving: outgoing.driving,
            }),
            note: self.note.clone(),
        }
    }
    fn is_asking(&self, id: u64) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.id == id)
    }
    /// False when that question is gone.
    fn answer(&mut self, id: u64, allow: bool) -> bool {
        match self.asked.take_if(|asked| asked.id == id) {
            Some(asked) => asked.answer.send(allow).is_ok(),
            None => false,
        }
    }
}

#[derive(Serialize)]
pub struct Permission {
    limited: bool,
    split: bool,
}

/// What macOS still has to allow, if anything. With `prompt` it shows its own dialog. Windows
/// asks for nothing.
fn missing(prompt: bool) -> Reply<Option<Permission>> {
    match nexus_phone::system_control(prompt).map(drop) {
        Ok(()) => Ok(None),
        Err(nexus_phone::ControlError::Permission { limited }) => Ok(Some(Permission {
            limited,
            split: split_permission(),
        })),
        Err(error) => Err(text(error)),
    }
}

#[tauri::command]
pub fn control_status(app: State<'_, App>) -> View {
    app.control.lock().unwrap().view()
}

/// Ask a connected computer for control. Returns the missing permission instead of asking
/// when this one could not follow through.
#[tauri::command]
pub async fn control_start(
    handle: AppHandle,
    app: State<'_, App>,
    fingerprint: String,
    prompt: bool,
) -> Reply<Option<Permission>> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Err("Sharing the keyboard and mouse works only on macOS and Windows.".into());
    }
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    if let Some(permission) = missing(prompt)? {
        return Ok(Some(permission));
    }
    start(handle, fingerprint, connection)?;
    Ok(None)
}

/// Give up asking, or take the keyboard and mouse back.
#[tauri::command]
pub fn control_leave(app: State<'_, App>) {
    if let Some(outgoing) = app.control.lock().unwrap().outgoing.take() {
        let _ = outgoing.stop.send(());
    }
}

/// Answer a computer that asked. A yes without the permission leaves the question open and
/// returns what is missing.
#[tauri::command]
pub async fn control_answer(
    app: State<'_, App>,
    id: u64,
    allow: bool,
    prompt: bool,
) -> Reply<Option<Permission>> {
    if allow && app.control.lock().unwrap().is_asking(id) {
        if let Some(permission) = missing(prompt)? {
            return Ok(Some(permission));
        }
    }
    if app.control.lock().unwrap().answer(id, allow) || !allow {
        Ok(None)
    } else {
        Err("The other computer is no longer asking.".into())
    }
}

/// End the control another computer has over this one.
#[tauri::command]
pub fn control_stop(app: State<'_, App>) {
    if let Some(hosted) = app.control.lock().unwrap().hosted.take() {
        let _ = hosted.stop.send(());
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start(_: AppHandle, _: String, _: Connection) -> Reply<()> {
    Err("not available".into())
}
/// Without an adapter nothing answers, so a request is refused after a while.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn welcome(_: &AppHandle, _: String, _: Connection) {}

#[cfg(any(target_os = "macos", windows))]
use live::start;
#[cfg(any(target_os = "macos", windows))]
pub use live::welcome;

#[cfg(any(target_os = "macos", windows))]
mod live {
    use super::*;
    use nexus_platform::{screen_locked, Capture, SystemInjector};
    use nexus_transport::{control, trust};
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };
    use tauri::{async_runtime::spawn, Manager};
    use tokio::sync::mpsc;

    /// About a second of the fastest mice. More than this waiting means the other side hangs.
    const QUEUE: usize = 1024;

    pub fn start(handle: AppHandle, peer: String, connection: Connection) -> Reply<()> {
        let app = handle.state::<App>();
        let (stop, stopped) = oneshot::channel::<()>();
        let id = {
            let mut state = app.control.lock().unwrap();
            if state.outgoing.is_some() {
                return Err("You are already using or asking another computer.".into());
            }
            if state.hosted.is_some() || state.asked.is_some() {
                return Err("Another computer is using this one, or asking to.".into());
            }
            state.last += 1;
            state.note = None;
            state.outgoing = Some(Outgoing {
                id: state.last,
                peer: peer.clone(),
                driving: false,
                stop,
            });
            state.last
        };
        spawn({
            let handle = handle.clone();
            async move {
                let result = tokio::select! {
                    result = drive(&handle, id, &connection) => Some(result),
                    _ = stopped => None,
                };
                let app = handle.state::<App>();
                let mut state = app.control.lock().unwrap();
                state.outgoing.take_if(|outgoing| outgoing.id == id);
                if let Some(result) = result {
                    let text = result.unwrap_or_else(|reason| reason);
                    state.note = Some(Note { peer, text });
                }
            }
        });
        Ok(())
    }

    /// Returns why it ended. Dropping it at any point gives the keyboard and mouse back.
    async fn drive(handle: &AppHandle, id: u64, connection: &Connection) -> Reply<String> {
        let (events, inbox) = mpsc::channel(QUEUE);
        let capture = Mutex::new(None);
        let why = Arc::new(Mutex::new(None));
        let granted = || {
            let report = why.clone();
            // The capture owns `events`, so its end is also the end of `control::drive`.
            let started = Capture::start(
                move |event| events.try_send(event).is_ok(),
                move |ended| *report.lock().unwrap() = Some(ended.to_string()),
            );
            match started {
                Ok(started) => {
                    *capture.lock().unwrap() = Some(started);
                    let app = handle.state::<App>();
                    let mut state = app.control.lock().unwrap();
                    if let Some(outgoing) = state.outgoing.as_mut().filter(|now| now.id == id) {
                        outgoing.driving = true;
                    }
                }
                Err(error) => *why.lock().unwrap() = Some(error),
            }
        };
        let result = control::drive(connection, inbox, granted).await;
        drop(capture.lock().unwrap().take());
        let ended = why.lock().unwrap().take();
        match (ended, result) {
            (Some(ended), _) => Ok(ended),
            (None, Err(error)) => Err(text(error)),
            (None, Ok(())) => Ok("control ended".into()),
        }
    }

    /// Let the computer at the other end ask for control for as long as it stays connected.
    pub fn welcome(handle: &AppHandle, peer: String, connection: Connection) {
        let handle = handle.clone();
        spawn(async move {
            while connection.close_reason().is_none() {
                let _ = host(&handle, &peer, &connection).await;
                // Keeps a computer that asks again and again from holding this one up.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    /// Clears what one request left behind, however it ended.
    struct Tidy<'a>(&'a AppHandle, u64);
    impl Drop for Tidy<'_> {
        fn drop(&mut self) {
            let app = self.0.state::<App>();
            let mut state = app.control.lock().unwrap();
            state.asked.take_if(|asked| asked.id == self.1);
            state.hosted.take_if(|hosted| hosted.id == self.1);
        }
    }

    async fn host(handle: &AppHandle, peer: &str, connection: &Connection) -> Reply<()> {
        let app = handle.state::<App>();
        let id = {
            let mut state = app.control.lock().unwrap();
            state.last += 1;
            state.last
        };
        let _tidy = Tidy(handle, id);
        let (stop, stopped) = oneshot::channel::<()>();
        // Runs only once the other computer has asked.
        let approve = async {
            let (answer, answered) = oneshot::channel();
            let peer = peer.to_owned();
            app.control.lock().unwrap().asked = Some(Asked { id, peer, answer });
            show(handle);
            answered.await.unwrap_or(false)
        };
        let allowed = || {
            trust::get(peer).is_ok()
                && !screen_locked()
                && app.control.lock().unwrap().outgoing.is_none()
        };
        let stopped = async {
            let _ = stopped.await;
        };
        let injector = || {
            let peer = peer.to_owned();
            app.control.lock().unwrap().hosted = Some(Hosted { id, peer, stop });
            Ok(SystemInjector::default())
        };
        control::host(connection, &app.owner, approve, allowed, stopped, injector)
            .await
            .map_err(text)
    }

    fn show(handle: &AppHandle) {
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_answer_never_reaches_the_next_question() {
        let mut state = Control::default();
        let (answer, mut answered) = oneshot::channel();
        let peer = "B".to_owned();
        state.asked = Some(Asked {
            id: 2,
            peer,
            answer,
        });
        assert!(!state.answer(1, true));
        assert!(state.is_asking(2) && answered.try_recv().is_err());
        assert!(state.answer(2, true));
        assert_eq!(answered.try_recv(), Ok(true));
        assert!(!state.answer(2, true));
    }
}
