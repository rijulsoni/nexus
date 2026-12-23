//! Files between this computer and another one. Someone here says yes to each offer, except from a
//! computer that may use this one without asking. The WebView never learns paths.
use crate::{show, text, App, Reply};
use nexus_transport::{
    transfer::{Item, Progress, Transfers},
    trust,
};
use serde::Serialize;
use std::{
    future::Future,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};
use tauri::{async_runtime::spawn, AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;

#[derive(Default)]
pub struct Files {
    pub transfers: Transfers,
    state: Mutex<Now>,
}
#[derive(Default)]
struct Now {
    last: u64,
    asked: Option<Asked>,
    incoming: Option<Moving>,
    outgoing: Option<Moving>,
    /// How the last ones ended.
    ended: Option<Ended>,
    saved: Option<PathBuf>,
}
struct Asked {
    id: u64,
    peer: String,
    files: Vec<Item>,
    answer: oneshot::Sender<bool>,
}
struct Moving {
    peer: String,
    /// Absent until the other side agreed.
    progress: Option<Progress>,
    stop: Option<oneshot::Sender<()>>,
}
#[derive(Clone, Serialize)]
struct Ended {
    peer: String,
    incoming: bool,
    count: usize,
    error: Option<String>,
}

#[derive(Serialize)]
struct Question {
    id: u64,
    peer: String,
    names: Vec<String>,
    /// How many more names there are.
    more: usize,
    count: usize,
    size: u64,
}
#[derive(Serialize)]
struct Bar {
    peer: String,
    name: Option<String>,
    percent: u8,
    waiting: usize,
}
#[derive(Serialize)]
pub struct View {
    asked: Option<Question>,
    incoming: Option<Bar>,
    outgoing: Option<Bar>,
    ended: Option<Ended>,
}

/// How many names a question shows.
const NAMES: usize = 5;

impl Files {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}
impl From<&Moving> for Bar {
    fn from(moving: &Moving) -> Self {
        let progress = moving.progress.as_ref();
        Self {
            peer: moving.peer.clone(),
            name: progress.map(|progress| progress.name.clone()),
            percent: progress.map_or(0, |progress| progress.percent),
            waiting: progress.map_or(0, |progress| progress.waiting),
        }
    }
}

/// What was chosen over there: files, and folders once each.
fn names(files: &[Item]) -> Vec<String> {
    let mut folders = std::collections::HashSet::new();
    let name = |file: &Item| match file.folders.first() {
        None => Some(file.name.clone()),
        Some(folder) => folders
            .insert(folder.clone())
            .then(|| format!("{folder} (folder)")),
    };
    files.iter().filter_map(name).collect()
}

#[tauri::command]
pub fn files_status(app: State<'_, App>) -> View {
    let now = app.files.now();
    View {
        asked: now.asked.as_ref().map(|asked| {
            let mut names = names(&asked.files);
            let more = names.len().saturating_sub(NAMES);
            names.truncate(NAMES);
            Question {
                id: asked.id,
                peer: asked.peer.clone(),
                names,
                more,
                count: asked.files.len(),
                size: asked.files.iter().map(|file| file.size).sum(),
            }
        }),
        incoming: now.incoming.as_ref().map(Bar::from),
        outgoing: now.outgoing.as_ref().map(Bar::from),
        ended: now.ended.clone(),
    }
}

/// Ask which files to send to a connected computer.
#[tauri::command]
pub async fn files_send(
    window: tauri::WebviewWindow,
    app: State<'_, App>,
    fingerprint: String,
) -> Reply<()> {
    app.connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let (done, chosen) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Send files")
        .pick_files(move |files| {
            let _ = done.send(files);
        });
    let Ok(Some(files)) = chosen.await else {
        return Ok(());
    };
    let paths = files
        .into_iter()
        .map(|file| file.into_path().map_err(text))
        .collect::<Reply<Vec<_>>>()?;
    send(window.app_handle(), fingerprint, paths)
}

/// Send files to a connected computer, unless others are on their way.
pub fn send(handle: &AppHandle, peer: String, paths: Vec<PathBuf>) -> Reply<()> {
    let app = handle.state::<App>();
    let connection = app
        .connection(&peer)
        .ok_or("The other computer is not connected any more.")?;
    let (stop, stopped) = oneshot::channel();
    {
        let mut now = app.files.now();
        if now.outgoing.is_some() {
            return Err("Wait until the other files are sent.".into());
        }
        now.ended = None;
        now.outgoing = Some(Moving {
            peer: peer.clone(),
            progress: None,
            stop: Some(stop),
        });
    }
    let handle = handle.clone();
    spawn(async move {
        let app = handle.state::<App>();
        let busy = || {
            let (hosted, outgoing) = app.control.lock().unwrap().in_use();
            hosted.is_some() || outgoing.is_some()
        };
        let tell = |progress| {
            if let Some(moving) = &mut app.files.now().outgoing {
                moving.progress = Some(progress);
            }
        };
        let transfers = &app.files.transfers;
        let sending = transfers.send(&connection, paths, busy, tell, until(stopped));
        let (count, error) = match sending.await {
            Ok(count) => (count, None),
            Err(error) => (0, Some(error)),
        };
        let mut now = app.files.now();
        now.outgoing = None;
        now.ended = Some(Ended {
            peer,
            incoming: false,
            count,
            error,
        });
    });
    Ok(())
}

/// Dropping the other end is no wish to stop.
async fn until(stopped: oneshot::Receiver<()>) {
    if stopped.await.is_err() {
        std::future::pending().await
    }
}

#[tauri::command]
pub fn files_answer(app: State<'_, App>, id: u64, accept: bool) -> Reply<()> {
    let asked = app.files.now().asked.take_if(|asked| asked.id == id);
    let answered = asked.is_some_and(|asked| asked.answer.send(accept).is_ok());
    if answered || !accept {
        Ok(())
    } else {
        Err("The other computer is no longer sending.".into())
    }
}

#[tauri::command]
pub fn files_stop(app: State<'_, App>, incoming: bool) {
    let mut now = app.files.now();
    let moving = if incoming {
        &mut now.incoming
    } else {
        &mut now.outgoing
    };
    if let Some(stop) = moving.as_mut().and_then(|moving| moving.stop.take()) {
        let _ = stop.send(());
    }
}

/// Show the last file in its folder, without opening it.
#[tauri::command]
pub fn files_show(app: State<'_, App>) -> Reply<()> {
    let path = app.files.now().saved.clone();
    crate::show_file(&path.ok_or("No file has arrived yet.")?)
}

/// Takes a stream that another computer opened for files.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn arrived(
    handle: &AppHandle,
    peer: String,
    stream: impl Future<Output = Option<nexus_transport::transfer::Offered>> + Send + 'static,
) {
    let handle = handle.clone();
    spawn(async move {
        let Some(offer) = stream.await else { return };
        let app = handle.state::<App>();
        let folder = handle.path().download_dir();
        let files = offer.files.clone();
        let (stop, stopped) = oneshot::channel();
        // One at a time, so that nobody is flooded with questions.
        let turn = {
            let mut now = app.files.now();
            let free = now.incoming.is_none();
            if free {
                now.last += 1;
                now.incoming = Some(Moving {
                    peer: peer.clone(),
                    progress: None,
                    stop: Some(stop),
                });
            }
            free.then_some(now.last)
        };
        let decide = async {
            let Some(id) = turn else {
                return Err("the other computer is busy with other files".to_owned());
            };
            if trust::get(&peer).is_err() || nexus_platform::screen_locked() {
                return Err("the other computer takes no files now".to_owned());
            }
            if trust::unattended(&peer) {
                return Ok(true);
            }
            let (answer, answered) = oneshot::channel();
            app.files.now().asked = Some(Asked {
                id,
                peer: peer.clone(),
                files: files.clone(),
                answer,
            });
            show(&handle);
            Ok(answered.await.unwrap_or(false))
        };
        let tell = |progress| {
            if let Some(moving) = &mut app.files.now().incoming {
                moving.progress = Some(progress);
            }
        };
        let folder = folder.unwrap_or_else(|_| std::env::temp_dir());
        let result = offer.receive(&folder, decide, tell, until(stopped)).await;
        let Some(id) = turn else { return };
        let mut now = app.files.now();
        now.asked.take_if(|asked| asked.id == id);
        // Without progress it never began, and who said no here knows that.
        let began = now
            .incoming
            .take()
            .is_some_and(|moving| moving.progress.is_some());
        if began {
            if let Ok(paths) = &result {
                now.saved = paths.last().cloned();
            }
            now.ended = Some(Ended {
                peer,
                incoming: true,
                count: files.len(),
                error: result.err(),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_names_each_folder_once() {
        let item = |name: &str, folders: &[&str]| Item {
            name: name.into(),
            size: 1,
            folders: folders.iter().map(|name| name.to_string()).collect(),
        };
        let files = [
            item("a", &["Trip"]),
            item("b", &["Trip", "day 1"]),
            item("c", &[]),
        ];
        assert_eq!(names(&files), ["Trip (folder)", "c"]);
    }
}
