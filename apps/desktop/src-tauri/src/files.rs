//! Files between this computer and another one. Someone here says yes to each offer, except from a
//! computer that may use this one without asking. Files that were copied while both share the
//! clipboard come without a question too, but only to be pasted. The WebView never learns paths.
use crate::{show, text, App, Reply};
use nexus_transport::{
    control::Connection,
    transfer::{Item, Offered, Progress, Transfers, STOPPED, STOPPED_THERE},
    trust,
};
use serde::Serialize;
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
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
    /// Counts what was copied here, so that only the latest is sent on.
    copies: u64,
}
struct Asked {
    id: u64,
    peer: String,
    files: Vec<Item>,
    answer: oneshot::Sender<bool>,
}
struct Moving {
    peer: String,
    /// For the clipboard.
    copied: bool,
    /// Absent until the other side agreed.
    progress: Option<Progress>,
    stop: Option<oneshot::Sender<()>>,
}
#[derive(Clone, Serialize)]
struct Ended {
    peer: String,
    incoming: bool,
    /// They are not in Downloads but can be pasted.
    copied: bool,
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
            copied: false,
            progress: None,
            stop: Some(stop),
        });
    }
    let handle = handle.clone();
    spawn(async move { move_out(&handle, peer, connection, paths, false, stopped).await });
    Ok(())
}

/// Sends what `outgoing` was set for.
async fn move_out(
    handle: &AppHandle,
    peer: String,
    connection: Connection,
    paths: Vec<PathBuf>,
    copied: bool,
    stopped: oneshot::Receiver<()>,
) {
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
    let stop = until(stopped);
    let result = if copied {
        transfers
            .send_copied(&connection, paths, busy, tell, stop)
            .await
    } else {
        transfers.send(&connection, paths, busy, tell, stop).await
    };
    let mut now = app.files.now();
    now.outgoing = None;
    // A copy that went well is of no interest here, and neither is one that another replaced.
    if copied && result.as_ref().err().is_none_or(|error| error == STOPPED) {
        return;
    }
    now.ended = Some(Ended {
        peer,
        incoming: false,
        copied,
        count: result.as_ref().map_or(0, |count| *count),
        error: result.err(),
    });
}

/// How long a copy waits for the one before to end, and how often it looks.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const PATIENCE: u32 = 60;
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const LOOK: Duration = Duration::from_millis(50);

/// Files were copied here: brings them to the clipboards of the computers `to`, one after the
/// other. A newer copy takes the place of this one.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn copied(handle: &AppHandle, to: Vec<String>, paths: Vec<PathBuf>) {
    let handle = handle.clone();
    let number = forget_copy(&handle);
    spawn(async move {
        let app = handle.state::<App>();
        for peer in to {
            if trust::get(&peer).is_err() || nexus_platform::screen_locked() {
                continue;
            }
            let Some(connection) = app.connection(&peer) else {
                continue;
            };
            let mut stopped = None;
            for _ in 0..PATIENCE {
                {
                    let mut now = app.files.now();
                    if now.copies != number {
                        return;
                    }
                    if now.outgoing.is_none() {
                        let (stop, stops) = oneshot::channel();
                        now.outgoing = Some(Moving {
                            peer: peer.clone(),
                            copied: true,
                            progress: None,
                            stop: Some(stop),
                        });
                        stopped = Some(stops);
                        break;
                    }
                }
                tokio::time::sleep(LOOK).await;
            }
            // Files that were sent on purpose are not held up for a copy.
            let Some(stopped) = stopped else { return };
            move_out(&handle, peer, connection, paths.clone(), true, stopped).await;
        }
    });
}
/// Something else was copied here, or sharing ended. Returns the number of the new copy.
pub fn forget_copy(handle: &AppHandle) -> u64 {
    let app = handle.state::<App>();
    let mut now = app.files.now();
    now.copies += 1;
    // What came before cannot be pasted any more.
    now.ended.take_if(|ended| ended.copied);
    if let Some(moving) = now.outgoing.as_mut().filter(|moving| moving.copied) {
        if let Some(stop) = moving.stop.take() {
            let _ = stop.send(());
        }
    }
    now.copies
}

/// Where files wait to be pasted. Nothing there outlives the next copy or the next start.
fn waiting_room(handle: &AppHandle) -> Reply<PathBuf> {
    Ok(handle.path().app_cache_dir().map_err(text)?.join("copied"))
}
/// Deletes what waits there, except `keep`. What is just being pasted on Windows stays.
fn sweep(room: &Path, keep: Option<&Path>) {
    for entry in std::fs::read_dir(room).into_iter().flatten().flatten() {
        if Some(entry.path().as_path()) != keep {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
/// At the start.
pub fn clean(handle: &AppHandle) {
    if let Ok(room) = waiting_room(handle) {
        std::thread::spawn(move || sweep(&room, None));
    }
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
    stream: impl Future<Output = Option<Offered>> + Send + 'static,
) {
    let handle = handle.clone();
    spawn(async move {
        let Some(offer) = stream.await else { return };
        let app = handle.state::<App>();
        if offer.copied {
            return arrived_copied(&handle, peer, offer).await;
        }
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
                    copied: false,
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
                copied: false,
                count: files.len(),
                error: result.err(),
            });
        }
    });
}

/// Files that were copied over there. Nobody is asked, as with copied text, and they are put on
/// the clipboard here unless something else was copied in the meantime.
#[cfg(not(any(target_os = "macos", windows)))]
async fn arrived_copied(_: &AppHandle, _: String, _: Offered) {}
#[cfg(any(target_os = "macos", windows))]
async fn arrived_copied(handle: &AppHandle, peer: String, offer: Offered) {
    use nexus_platform::clip as board;
    let app = handle.state::<App>();
    let count = offer.files.len();
    let version = board::version();
    let (stop, stopped) = oneshot::channel();
    let (mut stop, mut number) = (Some(stop), None);
    // The copy before may still be ending.
    for _ in 0..PATIENCE {
        {
            let mut now = app.files.now();
            if now.incoming.is_none() {
                now.last += 1;
                number = Some(now.last);
                now.incoming = Some(Moving {
                    peer: peer.clone(),
                    copied: true,
                    progress: None,
                    stop: stop.take(),
                });
                break;
            }
        }
        tokio::time::sleep(LOOK).await;
    }
    let place = number.and_then(|number| {
        let started = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let name = format!("{}-{number}", started.as_millis());
        Some(waiting_room(handle).ok()?.join(name))
    });
    let decide = async {
        let Some(place) = &place else {
            return Err("the other computer is busy with other files".to_owned());
        };
        if !app.clip.is_on() || trust::get(&peer).is_err() || nexus_platform::screen_locked() {
            return Err("the other computer takes no copied files now".to_owned());
        }
        std::fs::create_dir_all(place).map_err(text)?;
        Ok(true)
    };
    let tell = |progress| {
        if let Some(moving) = &mut app.files.now().incoming {
            moving.progress = Some(progress);
        }
    };
    let folder = place.clone().unwrap_or_default();
    let result = offer.receive(&folder, decide, tell, until(stopped)).await;
    let Some(place) = place else {
        if number.is_some() {
            app.files.now().incoming = None;
        }
        return;
    };
    let result = result.and_then(|mut paths| {
        // A folder is named once for each file in it.
        let mut seen = std::collections::HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        board::write_files(&paths, version)
    });
    let kept = result == Ok(true);
    if let Some(room) = place.parent().filter(|_| kept) {
        sweep(room, Some(&place));
    } else {
        let _ = std::fs::remove_dir_all(&place);
    }
    let mut now = app.files.now();
    let began = now
        .incoming
        .take()
        .is_some_and(|moving| moving.progress.is_some());
    let replaced = matches!(&result, Ok(false))
        || matches!(&result, Err(error) if error == STOPPED || error == STOPPED_THERE);
    if began && !replaced {
        now.ended = Some(Ended {
            peer,
            incoming: true,
            copied: true,
            count,
            error: result.err(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_copy_waits_to_be_pasted() {
        let room = std::env::temp_dir().join(format!("nexus-room-{}", std::process::id()));
        for name in ["old", "new"] {
            std::fs::create_dir_all(room.join(name).join("Trip")).unwrap();
            std::fs::write(room.join(name).join("Trip/a"), b"x").unwrap();
        }
        sweep(&room, Some(&room.join("new")));
        assert!(!room.join("old").exists() && room.join("new/Trip/a").exists());
        sweep(&room, None);
        assert_eq!(std::fs::read_dir(&room).unwrap().count(), 0);
        std::fs::remove_dir(&room).unwrap();
        sweep(&room, None);
    }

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
