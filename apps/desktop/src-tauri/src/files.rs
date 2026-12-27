//! Files between this computer and another one. Someone here says yes to each offer, except from a
//! computer that may use this one without asking. Files that were copied while both share the
//! clipboard come without a question too, but only to be pasted. The WebView never learns paths.
use crate::{history, show, text, App, Reply};
use nexus_core::history::{Names, What};
use nexus_transport::{
    browse::{
        Answers, Browsing, Change, Close, Health, Listing, Order, Peek, Program, Wanted,
        NOT_ALLOWED,
    },
    control::Connection,
    transfer::{
        Item, Offered, Parcel, Progress, Transfers, PATIENCE as BREAK, STOPPED, STOPPED_THERE,
    },
    trust,
};
use serde::Serialize;
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn, AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;

#[derive(Default)]
pub struct Files {
    pub transfers: Transfers,
    pub browsing: Browsing,
    pub speed: nexus_transport::speed::Speed,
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
    /// Files that someone here asked another computer for: the key, whose, and when.
    wanted: Vec<(Vec<u8>, String, Instant)>,
    /// Files that another computer is about to send, and the folder that it chose for them.
    placed: Vec<Placed>,
    /// Counts what was copied here, so that only the latest is sent on.
    copies: u64,
    /// The computer whose screen fills the window, so files dropped there are for it.
    aim: Option<String>,
}
struct Placed {
    key: Vec<u8>,
    peer: String,
    folder: PathBuf,
    at: Instant,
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
    /// What the folder is called that they arrive in, if it is not Downloads.
    folder: Option<String>,
    /// Absent until the other side agreed.
    progress: Option<Progress>,
    /// The connection broke, and they go on over the next one.
    paused: bool,
    /// Which offer this is, to find it again.
    key: Vec<u8>,
    /// Changes when somebody else takes care of it.
    turn: u64,
    stop: Option<oneshot::Sender<()>>,
}
impl Moving {
    fn new(peer: &str, copied: bool, stop: Option<oneshot::Sender<()>>) -> Self {
        Self {
            peer: peer.to_owned(),
            copied,
            folder: None,
            progress: None,
            paused: false,
            key: Vec::new(),
            turn: 0,
            stop,
        }
    }
}
#[derive(Clone, Serialize)]
struct Ended {
    peer: String,
    incoming: bool,
    /// They are not in Downloads but can be pasted.
    copied: bool,
    count: usize,
    /// What the folder is called that they arrived in, if it is not Downloads.
    folder: Option<String>,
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
    paused: bool,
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
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
impl Files {
    /// Whether files are on their way between this computer and another one, or wait to be.
    pub fn are_moving(&self) -> bool {
        let now = self.now();
        now.incoming.is_some() || now.outgoing.is_some() || now.asked.is_some()
    }
    /// Whether the last ones did not all arrive.
    pub fn went_wrong(&self) -> bool {
        let now = self.now();
        now.ended
            .as_ref()
            .is_some_and(|ended| ended.error.is_some())
    }
}
/// How long files that were asked for may take to be offered.
const ON_ITS_WAY: Duration = Duration::from_secs(120);

impl Files {
    fn want(&self, peer: &str, key: &[u8]) {
        let mut now = self.now();
        now.wanted.retain(|(_, _, at)| at.elapsed() < ON_ITS_WAY);
        let one = (key.to_vec(), peer.to_owned(), Instant::now());
        now.wanted.push(one);
    }
    /// Whether someone here asked that computer for these files. Holds only once.
    fn is_wanted(&self, peer: &str, key: &[u8]) -> bool {
        let mut now = self.now();
        let ours = |(known, from, at): &(Vec<u8>, String, Instant)| {
            known == key && from == peer && at.elapsed() < ON_ITS_WAY
        };
        let found = now.wanted.iter().position(ours);
        found.map(|at| now.wanted.remove(at)).is_some()
    }
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn place(&self, peer: &str, folder: PathBuf, key: Vec<u8>) {
        let mut now = self.now();
        now.placed.retain(|one| one.at.elapsed() < ON_ITS_WAY);
        // One computer sends one lot at a time.
        now.placed.retain(|one| one.peer != peer);
        now.placed.push(Placed {
            key,
            peer: peer.to_owned(),
            folder,
            at: Instant::now(),
        });
    }
    /// The folder that this computer chose for files with that key, if it did. Holds only once.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn placed(&self, peer: &str, key: &[u8]) -> Option<PathBuf> {
        let mut now = self.now();
        let ours =
            |one: &Placed| one.key == key && one.peer == peer && one.at.elapsed() < ON_ITS_WAY;
        let at = now.placed.iter().position(ours)?;
        Some(now.placed.remove(at).folder)
    }
}

/// What is in a folder of another computer.
#[derive(Serialize)]
pub struct Folder {
    folder: String,
    parent: String,
    entries: Vec<Entry>,
    more: bool,
}
#[derive(Serialize)]
struct Entry {
    name: String,
    path: String,
    folder: bool,
    size: u64,
    changed: u64,
}

/// Look into a folder of a connected computer, or where to begin with an empty one.
#[tauri::command]
pub async fn files_look(app: State<'_, App>, fingerprint: String, folder: String) -> Reply<Folder> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let found = app.files.browsing.look(&connection, &folder).await?;
    Ok(found.into())
}

/// Find files and folders of a connected computer by their names, in a folder and all inside it, or
/// everywhere in the user's own folders if it is empty.
#[tauri::command]
pub async fn files_search(
    app: State<'_, App>,
    fingerprint: String,
    folder: String,
    words: String,
) -> Reply<Folder> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let browsing = &app.files.browsing;
    let found = browsing.search(&connection, &folder, &words).await?;
    Ok(found.into())
}

/// What a file of a connected computer looks like inside. The answer is the width and the height of
/// a picture in four bytes each, its pixels, and then how a text begins. Any of them may be empty.
#[tauri::command]
pub async fn files_peek(
    app: State<'_, App>,
    fingerprint: String,
    path: String,
) -> Reply<tauri::ipc::Response> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let peek = app.files.browsing.peek(&connection, &path).await?;
    let sizes = [peek.width.to_be_bytes(), peek.height.to_be_bytes()].concat();
    let all = [&sizes[..], &peek.pixels, peek.text.as_bytes()].concat();
    Ok(tauri::ipc::Response::new(all))
}

/// Make a folder within another one of a connected computer.
#[tauri::command]
pub async fn files_folder(
    app: State<'_, App>,
    fingerprint: String,
    within: String,
    name: String,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let browsing = &app.files.browsing;
    browsing.new_folder(&connection, &within, &name).await
}

/// Give a file or folder of a connected computer another name.
#[tauri::command]
pub async fn files_rename(
    app: State<'_, App>,
    fingerprint: String,
    path: String,
    name: String,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    app.files.browsing.rename(&connection, &path, &name).await
}

/// Put files and folders of a connected computer into its Trash.
#[tauri::command]
pub async fn files_trash(
    app: State<'_, App>,
    fingerprint: String,
    paths: Vec<String>,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    app.files.browsing.trash(&connection, paths).await
}

/// How fast the connection to that computer is.
#[derive(Serialize)]
pub struct Found {
    up: f64,
    down: f64,
    quiet: f64,
    busy: f64,
    lost: f64,
}
#[tauri::command]
pub async fn speed_test(app: State<'_, App>, fingerprint: String) -> Reply<Found> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let found = app.files.speed.measure(&connection).await?;
    Ok(Found {
        up: found.up,
        down: found.down,
        quiet: found.quiet,
        busy: found.busy,
        lost: found.lost,
    })
}

/// How busy another computer is, in bytes apart from the first. What it does not know is 0.
#[derive(Serialize)]
pub struct Busy {
    processor: u32,
    memory_used: u64,
    memory: u64,
    disk_free: u64,
    disk: u64,
}
#[tauri::command]
pub async fn health(app: State<'_, App>, fingerprint: String) -> Reply<Busy> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let found = app.files.browsing.health(&connection).await?;
    Ok(Busy {
        processor: found.processor,
        memory_used: found.memory_used,
        memory: found.memory,
        disk_free: found.disk_free,
        disk: found.disk,
    })
}
/// Tells another computer that is trusted how busy this one is.
#[cfg(any(target_os = "macos", windows))]
fn health_here(peer: &str) -> Reply<Health> {
    if trust::get(peer).is_err() {
        return Err("that computer is not paired any more".into());
    }
    let now = nexus_platform::health();
    Ok(Health {
        processor: now.processor.into(),
        memory_used: now.memory_used,
        memory: now.memory,
        disk_free: now.disk_free,
        disk: now.disk,
    })
}
#[cfg(not(any(target_os = "macos", windows)))]
#[allow(dead_code)]
fn health_here(_: &str) -> Reply<Health> {
    Err("this system does not say".into())
}

/// A program that is open on another computer.
#[derive(Serialize)]
pub struct Running {
    id: u32,
    name: String,
    /// In percent, of all processors there.
    processor: u32,
    memory: u64,
    stuck: bool,
}
#[tauri::command]
pub async fn programs(app: State<'_, App>, fingerprint: String) -> Reply<Vec<Running>> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let found = app.files.browsing.programs(&connection).await?;
    let running = |one: Program| Running {
        id: one.id,
        name: one.name,
        processor: one.processor,
        memory: one.memory,
        stuck: one.stuck,
    };
    Ok(found.into_iter().map(running).collect())
}
/// Asks a program over there to close, or ends it at once.
#[tauri::command]
pub async fn program_close(
    app: State<'_, App>,
    fingerprint: String,
    id: u32,
    name: String,
    force: bool,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let close = Close { id, name, force };
    app.files.browsing.close(&connection, close).await
}
/// Tells another computer which programs are open here, or closes one for it.
#[cfg(any(target_os = "macos", windows))]
fn programs_here(handle: &AppHandle, peer: &str, close: Option<Close>) -> Reply<Vec<Program>> {
    use nexus_platform::programs;
    if let Some(Close { id, name, force }) = close {
        programs::close(id, &name, force)?;
        history::note(handle, peer, What::Closed(Names::new(vec![name])));
        return Ok(Vec::new());
    }
    let program = |one: programs::Program| Program {
        id: one.id,
        name: one.name,
        processor: one.processor.into(),
        memory: one.memory,
        stuck: one.stuck,
    };
    Ok(programs::programs().into_iter().map(program).collect())
}

impl From<Listing> for Folder {
    fn from(found: Listing) -> Self {
        let entries = found.entries.into_iter().map(|entry| Entry {
            name: entry.name,
            path: entry.path,
            folder: entry.folder,
            size: entry.size,
            changed: entry.changed,
        });
        Self {
            folder: found.folder,
            parent: found.parent,
            entries: entries.collect(),
            more: found.more,
        }
    }
}

/// Get files and folders of a connected computer. They arrive in Downloads like others.
#[tauri::command]
pub async fn files_get(app: State<'_, App>, fingerprint: String, paths: Vec<String>) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let wanted = Wanted::new(paths)?;
    let key = wanted.key.clone();
    {
        let now = app.files.now();
        if now.incoming.as_ref().is_some_and(|moving| !moving.paused) {
            return Err("Wait until the other files have arrived.".into());
        }
    }
    app.files.want(&fingerprint, &key);
    let result = app.files.browsing.want(&connection, wanted).await;
    if result.is_err() {
        app.files.is_wanted(&fingerprint, &key);
    }
    result
}

/// Lock a connected computer, put it to sleep or restart it.
#[tauri::command]
pub async fn power_ask(
    app: State<'_, App>,
    fingerprint: String,
    what: nexus_phone::Power,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    app.files
        .browsing
        .order(&connection, Order::Power(what))
        .await
}

/// Turn the screen of the computer that is used from here black over there, or no more.
#[tauri::command]
pub async fn screen_hide(app: State<'_, App>, fingerprint: String, on: bool) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    app.files.browsing.order(&connection, Order::Hide(on)).await
}

/// Where someone at another computer can begin to look here.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn beginning(handle: &AppHandle) -> Vec<(String, PathBuf)> {
    let paths = handle.path();
    [
        ("Desktop", paths.desktop_dir()),
        ("Documents", paths.document_dir()),
        ("Downloads", paths.download_dir()),
        ("Pictures", paths.picture_dir()),
        ("Home", paths.home_dir()),
    ]
    .into_iter()
    .filter_map(|(name, path)| Some((name.to_owned(), path.ok()?)))
    .collect()
}

/// The same for a phone, or what is in one of the folders.
pub fn for_phone(handle: &AppHandle, folder: Option<&Path>) -> Reply<nexus_phone::Folder> {
    let found = nexus_transport::browse::look_here(folder, || beginning(handle))?;
    Ok(on_phone(found))
}
/// What has these words in its name, for a phone. It ends early once `stopped`.
pub fn found_for_phone(
    handle: &AppHandle,
    folder: Option<&Path>,
    words: &str,
    stopped: &dyn Fn() -> bool,
) -> Reply<nexus_phone::Folder> {
    let start = || beginning(handle);
    let found = nexus_transport::browse::search_here(folder, words, start, stopped)?;
    Ok(on_phone(found))
}
fn on_phone(found: Listing) -> nexus_phone::Folder {
    let entry = |entry: nexus_transport::browse::Entry| nexus_phone::Entry {
        name: entry.name,
        path: entry.path,
        folder: entry.folder,
        size: entry.size,
    };
    nexus_phone::Folder {
        folder: found.folder,
        parent: found.parent,
        entries: found.entries.into_iter().map(entry).collect(),
        more: found.more,
    }
}

/// Shows another computer what is in a file here: a text, or else a small picture.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn peek(path: PathBuf) -> Reply<Peek> {
    if let Some(text) = nexus_core::change::glimpse(&path) {
        return Ok(Peek {
            text,
            ..Peek::default()
        });
    }
    #[cfg(any(target_os = "macos", windows))]
    if let Some(thumb) = nexus_platform::thumb::thumb(&path) {
        return Ok(Peek {
            text: String::new(),
            width: thumb.width,
            height: thumb.height,
            pixels: thumb.pixels,
        });
    }
    Ok(Peek::default())
}

/// Does what another computer wants with files here.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn change(handle: &AppHandle, peer: &str, change: Change) -> Reply<()> {
    use nexus_core::change;
    let kept: Vec<PathBuf> = beginning(handle)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    match change {
        Change::New { within, name } => {
            change::new_folder(&within, &name)?;
            let made = Names::new(vec![name.trim().to_owned()]);
            history::note(handle, peer, What::Made(made));
        }
        Change::Rename { path, name } => {
            change::may_change(&path, &kept)?;
            change::rename(&path, &name)?;
            history::note(handle, peer, What::Renamed(names_of(&[path])));
        }
        Change::Trash(paths) => {
            for path in &paths {
                change::may_change(path, &kept)?;
            }
            let mut gone = Vec::new();
            let mut result = Ok(());
            for path in paths {
                result = trash(&path);
                if result.is_err() {
                    break;
                }
                gone.push(path);
            }
            if !gone.is_empty() {
                history::note(handle, peer, What::Trashed(names_of(&gone)));
            }
            result?;
        }
    }
    Ok(())
}
#[cfg(any(target_os = "macos", windows))]
fn trash(path: &Path) -> Reply<()> {
    nexus_platform::trash::trash(path)
}
#[cfg(not(any(target_os = "macos", windows)))]
#[allow(dead_code)]
fn trash(_: &Path) -> Reply<()> {
    Err("this system has no Trash that NEXUS knows".into())
}

/// Another computer looks through the folders here, wants to lock or restart, or answers. Only one
/// that may use this computer without asking can, since it could do all that anyway.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn asked(
    handle: &AppHandle,
    peer: String,
    connection: &Connection,
    kind: u8,
    stream: nexus_transport::browse::Stream,
) {
    let (handle, connection) = (handle.clone(), connection.clone());
    spawn(async move {
        let app = handle.state::<App>();
        let allowed = || {
            if !trust::unattended(&peer) {
                return Err(NOT_ALLOWED.to_owned());
            }
            if nexus_platform::screen_locked() {
                return Err("that computer is locked".to_owned());
            }
            Ok(())
        };
        let start = {
            let handle = handle.clone();
            move || beginning(&handle)
        };
        let give = async |paths: Vec<PathBuf>, key| {
            let wanted = names_of(&paths);
            let mut parcel = Parcel::wanted(paths, key);
            // Before the answer, which can then say what is wrong.
            parcel.find().await?;
            send_parcel(&handle, peer.clone(), parcel, None)
                .map_err(|_| "that computer is still sending other files".to_owned())?;
            // Now, because some of them may arrive even if it breaks off.
            history::note(&handle, &peer, What::Took(wanted));
            Ok(())
        };
        let browsing = &app.files.browsing;
        let answers = Answers {
            allowed,
            looked: || history::looked(&handle, &peer),
            start,
            give,
            place: |folder, key| app.files.place(&peer, folder, key),
            peek,
            change: {
                let (handle, peer) = (handle.clone(), peer.clone());
                move |wanted| change(&handle, &peer, wanted)
            },
            obey: |order| {
                use nexus_phone::Power;
                let (done, what) = match order {
                    Order::Power(power) => (
                        crate::power(power),
                        match power {
                            Power::Lock => What::Locked,
                            Power::Sleep => What::Slept,
                            Power::Restart => What::Restarted,
                        },
                    ),
                    Order::Hide(on) => (crate::control::hide(&handle, &peer, on), What::Hid),
                };
                if done.is_ok() && order != Order::Hide(false) {
                    history::note(&handle, &peer, what);
                }
                done
            },
            message: |text| crate::talk::arrived(&handle, &peer, text),
            health: {
                let peer = peer.clone();
                move || health_here(&peer)
            },
            programs: {
                let (handle, peer) = (handle.clone(), peer.clone());
                move |close| programs_here(&handle, &peer, close)
            },
        };
        let _ = browsing.arrived(&connection, kind, stream, answers).await;
    });
}

impl From<&Moving> for Bar {
    fn from(moving: &Moving) -> Self {
        let progress = moving.progress.as_ref();
        Self {
            peer: moving.peer.clone(),
            name: progress.map(|progress| progress.name.clone()),
            percent: progress.map_or(0, |progress| progress.percent),
            waiting: progress.map_or(0, |progress| progress.waiting),
            paused: moving.paused,
        }
    }
}

/// What the files and folders are called, without where they are.
fn names_of(paths: &[PathBuf]) -> Names {
    let name = |path: &PathBuf| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    Names::new(paths.iter().map(name).collect())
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
    match choose(&window).await? {
        Some(paths) => send(window.app_handle(), fingerprint, paths),
        None => Ok(()),
    }
}
/// The same, but into a folder of that computer, which has to let this one look there. False if
/// nothing was chosen.
#[tauri::command]
pub async fn files_put(
    window: tauri::WebviewWindow,
    app: State<'_, App>,
    fingerprint: String,
    folder: String,
) -> Reply<bool> {
    let Some(paths) = choose(&window).await? else {
        return Ok(false);
    };
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    if app.files.now().outgoing.is_some() {
        return Err("Wait until the other files are sent.".into());
    }
    let sent = names_of(&paths);
    let key = nexus_transport::browse::new_key()?;
    let mut parcel = Parcel::wanted(paths, key.clone());
    // First, because the other computer does not wait long for them.
    parcel.find().await?;
    app.files.browsing.place(&connection, &folder, key).await?;
    send_parcel(window.app_handle(), fingerprint, parcel, Some(sent))?;
    Ok(true)
}
async fn choose(window: &tauri::WebviewWindow) -> Reply<Option<Vec<PathBuf>>> {
    let (done, chosen) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Send files")
        .pick_files(move |files| {
            let _ = done.send(files);
        });
    let Ok(Some(files)) = chosen.await else {
        return Ok(None);
    };
    files
        .into_iter()
        .map(|file| file.into_path().map_err(text))
        .collect::<Reply<Vec<_>>>()
        .map(Some)
}

/// Files that are dropped on the window from now on are for that computer, or nobody in particular.
#[tauri::command]
pub fn files_aim(app: State<'_, App>, fingerprint: Option<String>) {
    app.files.now().aim = fingerprint;
}
/// What the page learns when files are dragged over the window or dropped on it.
#[derive(Clone, Serialize)]
struct Dragged {
    over: bool,
    sent: bool,
    error: Option<String>,
}
/// Files are dragged over the window, or not any more.
pub fn dragged(handle: &AppHandle, over: bool) {
    if handle.state::<App>().files.now().aim.is_some() {
        let sent = false;
        let error = None;
        let _ = handle.emit("dragged", Dragged { over, sent, error });
    }
}
/// Sends dropped files to the computer whose screen is shown. False if there is none.
pub fn dropped(handle: &AppHandle, paths: &[PathBuf]) -> bool {
    let Some(peer) = handle.state::<App>().files.now().aim.clone() else {
        return false;
    };
    let error = send(handle, peer, paths.to_vec()).err();
    let sent = error.is_none();
    let over = false;
    let _ = handle.emit("dragged", Dragged { over, sent, error });
    true
}

/// Send files to a connected computer, unless others are on their way.
pub fn send(handle: &AppHandle, peer: String, paths: Vec<PathBuf>) -> Reply<()> {
    let sent = names_of(&paths);
    send_parcel(handle, peer, Parcel::new(paths, false), Some(sent))
}
/// `sent` is noted once they have arrived.
fn send_parcel(handle: &AppHandle, peer: String, parcel: Parcel, sent: Option<Names>) -> Reply<()> {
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
        now.outgoing = Some(Moving::new(&peer, false, Some(stop)));
    }
    let handle = handle.clone();
    spawn(async move {
        let to = peer.clone();
        let arrived = move_out(&handle, peer, connection, parcel, false, stopped).await;
        if let Some(sent) = sent.filter(|_| arrived) {
            history::note(&handle, &to, What::Sent(sent));
        }
    });
    Ok(())
}

/// Sends what `outgoing` was set for. Returns whether it all arrived.
async fn move_out(
    handle: &AppHandle,
    peer: String,
    mut connection: Connection,
    mut parcel: Parcel,
    copied: bool,
    stopped: oneshot::Receiver<()>,
) -> bool {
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
    let pause = |paused| {
        if let Some(moving) = &mut app.files.now().outgoing {
            moving.paused = paused;
        }
    };
    let stop = until(stopped);
    tokio::pin!(stop);
    let result = loop {
        let transfers = &app.files.transfers;
        let result = transfers
            .send(&connection, &mut parcel, busy, tell, &mut stop)
            .await;
        let stopped = result.as_ref().err().is_none_or(|error| error == STOPPED);
        if stopped || connection.close_reason().is_none() || !parcel.can_go_on() {
            break result;
        }
        pause(true);
        connection = tokio::select! {
            next = next_connection(&app, &peer, &connection) => match next {
                Some(next) => next,
                None => break Err("the connection did not come back".into()),
            },
            _ = &mut stop => break Err(STOPPED.into()),
        };
        pause(false);
    };
    let arrived = result.is_ok();
    let mut now = app.files.now();
    now.outgoing = None;
    // A copy that went well is of no interest here, and neither is one that another replaced.
    if copied && result.as_ref().err().is_none_or(|error| error == STOPPED) {
        return arrived;
    }
    now.ended = Some(Ended {
        peer,
        incoming: false,
        copied,
        folder: None,
        count: result.as_ref().map_or(0, |count| *count),
        error: result.err(),
    });
    arrived
}

/// Waits for the computers to be connected again, however that happens.
async fn next_connection(app: &App, peer: &str, broken: &Connection) -> Option<Connection> {
    let until = Instant::now() + BREAK;
    while Instant::now() < until && trust::get(peer).is_ok() {
        let next = app.connection(peer);
        if let Some(next) = next.filter(|next| next.stable_id() != broken.stable_id()) {
            return Some(next);
        }
        tokio::time::sleep(AGAIN).await;
    }
    None
}
/// How often to look whether files can go on.
const AGAIN: Duration = Duration::from_millis(500);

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
                        now.outgoing = Some(Moving::new(&peer, true, Some(stop)));
                        stopped = Some(stops);
                        break;
                    }
                }
                tokio::time::sleep(LOOK).await;
            }
            // Files that were sent on purpose are not held up for a copy.
            let Some(stopped) = stopped else { return };
            let parcel = Parcel::new(paths.clone(), true);
            move_out(&handle, peer, connection, parcel, true, stopped).await;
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
        let files = offer.files.clone();
        let (key, again) = (offer.key.clone(), offer.again);
        let placed = app.files.placed(&peer, &key);
        // What goes on was begun by a task that knows the folder, and nobody else does.
        let (stop, stopped) = oneshot::channel();
        // One at a time, so that nobody is flooded with questions.
        let turn = if again {
            take_up(&app.files, &peer, &key, stop).await
        } else {
            begin(&app.files, &peer, &key, stop)
        };
        let decide = async {
            let Some(id) = turn else {
                return Err(if again {
                    "the other computer no longer has the first part. Send them again".to_owned()
                } else {
                    "the other computer is busy with other files".to_owned()
                });
            };
            // Someone agreed before the connection broke.
            if again && trust::get(&peer).is_ok() {
                return Ok(true);
            }
            if trust::get(&peer).is_err() || nexus_platform::screen_locked() {
                return Err("the other computer takes no files now".to_owned());
            }
            if trust::unattended(&peer) || app.files.is_wanted(&peer, &key) {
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
        let downloads = || handle.path().download_dir();
        let folder = placed
            .clone()
            .or_else(|| downloads().ok())
            .unwrap_or_else(std::env::temp_dir);
        let stop = until(stopped);
        tokio::pin!(stop);
        let mut result = offer.receive(&folder, decide, tell, &mut stop).await;
        let Some(id) = turn else { return };
        if let (Some(folder), Some(moving)) = (&placed, &mut app.files.now().incoming) {
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            moving.folder = Some(name.to_string_lossy().into_owned());
        }
        if result.is_err() && app.files.transfers.waits(&key) {
            match wait_for_more(&app.files, &key, id, stop).await {
                Some(reason) => result = Err(reason),
                // The next connection brought the rest.
                None => return,
            }
        }
        let mut now = app.files.now();
        now.asked.take_if(|asked| asked.id == id);
        // Without progress it never began, and who said no here knows that.
        let moving = now.incoming.take();
        if let Some(moving) = moving.filter(|moving| moving.progress.is_some()) {
            if let Ok(paths) = &result {
                now.saved = paths.last().cloned();
                let got = Names::new(names(&files));
                history::note(&handle, &peer, What::Got(got));
            }
            now.ended = Some(Ended {
                peer,
                incoming: true,
                copied: false,
                folder: moving.folder,
                count: files.len(),
                error: result.err(),
            });
        }
    });
}

/// Makes room for files that arrive, unless others do. What waits for its connection gives way to
/// new files from the same computer, because that one has given up on it. Returns the turn.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn begin(files: &Files, peer: &str, key: &[u8], stop: oneshot::Sender<()>) -> Option<u64> {
    let mut now = files.now();
    if let Some(old) = &now.incoming {
        if !old.paused || old.peer != peer {
            return None;
        }
        files.transfers.forget(&old.key);
    }
    now.last += 1;
    let turn = now.last;
    now.incoming = Some(Moving {
        key: key.to_vec(),
        turn,
        ..Moving::new(peer, false, Some(stop))
    });
    Some(turn)
}

/// Finds the place of files that go on. The old connection may take a moment to end.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
async fn take_up(files: &Files, peer: &str, key: &[u8], stop: oneshot::Sender<()>) -> Option<u64> {
    for _ in 0..PATIENCE {
        {
            let mut guard = files.now();
            let now = &mut *guard;
            let ours = now.incoming.as_mut();
            let ours = ours.filter(|old| old.peer == peer && old.key == key)?;
            if ours.paused {
                now.last += 1;
                ours.turn = now.last;
                ours.paused = false;
                ours.stop = Some(stop);
                return Some(ours.turn);
            }
        }
        tokio::time::sleep(LOOK).await;
    }
    None
}

/// Shows that files wait for the next connection. Returns why they did not go on, or nothing if
/// someone else has taken them up.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
async fn wait_for_more(
    files: &Files,
    key: &[u8],
    turn: u64,
    mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Option<String> {
    if let Some(moving) = &mut files.now().incoming {
        moving.paused = true;
    }
    loop {
        let stopped = tokio::select! {
            _ = &mut stop => true,
            _ = tokio::time::sleep(AGAIN) => false,
        };
        let now = files.now();
        if now
            .incoming
            .as_ref()
            .is_none_or(|moving| moving.turn != turn)
        {
            return None;
        }
        if stopped {
            files.transfers.forget(key);
            return Some(STOPPED.into());
        }
        if !files.transfers.waits(key) {
            return Some("the connection did not come back".into());
        }
    }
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
                now.incoming = Some(Moving::new(&peer, true, stop.take()));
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
            folder: None,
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
    fn files_that_were_asked_for_need_no_question_once() {
        let files = Files::default();
        files.want("a", b"one");
        assert!(!files.is_wanted("b", b"one") && !files.is_wanted("a", b"two"));
        assert!(files.is_wanted("a", b"one"));
        assert!(!files.is_wanted("a", b"one"));
        files.want("a", b"two");
        files.now().wanted[0].2 -= ON_ITS_WAY;
        assert!(!files.is_wanted("a", b"two"));
    }

    #[test]
    fn files_go_into_the_folder_that_their_sender_chose() {
        let files = Files::default();
        let folder = |name: &str| PathBuf::from(name);
        files.place("a", folder("/one"), b"one".to_vec());
        files.place("b", folder("/two"), b"two".to_vec());
        assert_eq!(files.placed("b", b"one"), None);
        assert_eq!(files.placed("a", b"one"), Some(folder("/one")));
        assert_eq!(files.placed("a", b"one"), None);
        // A new choice takes the place of one that was never used.
        files.place("b", folder("/three"), b"three".to_vec());
        assert_eq!(files.placed("b", b"two"), None);
        files.now().placed[0].at -= ON_ITS_WAY;
        assert_eq!(files.placed("b", b"three"), None);
    }

    #[test]
    fn files_that_wait_are_taken_up_or_give_way() {
        tauri::async_runtime::block_on(async {
            let files = Files::default();
            let stop = || oneshot::channel().0;
            let first = begin(&files, "a", b"one", stop()).unwrap();
            // One at a time, also from the same computer.
            assert!(begin(&files, "a", b"two", stop()).is_none());
            files.now().incoming.as_mut().unwrap().paused = true;
            assert!(begin(&files, "b", b"two", stop()).is_none());
            assert!(take_up(&files, "b", b"one", stop()).await.is_none());
            assert!(take_up(&files, "a", b"two", stop()).await.is_none());
            let next = take_up(&files, "a", b"one", stop()).await.unwrap();
            assert!(next > first && !files.now().incoming.as_ref().unwrap().paused);
            // The one who waited sees that it is not up to them any more.
            let never = std::future::pending();
            tokio::pin!(never);
            assert_eq!(wait_for_more(&files, b"one", first, never).await, None);

            files.now().incoming.as_mut().unwrap().paused = true;
            let new = begin(&files, "a", b"two", stop()).unwrap();
            assert!(new > next && files.now().incoming.as_ref().unwrap().key == b"two");
            // Stopped while it waited, and given up.
            let (stopped, never) = (async {}, std::future::pending());
            tokio::pin!(stopped, never);
            let reason = wait_for_more(&files, b"two", new, stopped).await;
            assert_eq!(reason.as_deref(), Some(STOPPED));
            let reason = wait_for_more(&files, b"two", new, never).await;
            assert!(reason.unwrap().contains("did not come back"));
        });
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
