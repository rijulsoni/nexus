//! A folder that this computer and another one keep the same. Someone has to choose one on each
//! side. What is compared, and that nothing is lost, is up to `nexus_core::same`.
use crate::{prefs, text, App, Reply};
use nexus_core::{
    config,
    same::{Plan, Same},
};
use nexus_transport::{
    control::Connection,
    same::{Answers, Keeping, There, NO_FOLDER, SILENT},
    trust,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tauri::{
    async_runtime::{spawn, spawn_blocking},
    AppHandle, Manager, State,
};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{oneshot, Notify};

/// How often to look for changes.
const LOOK: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Folders {
    keeping: Keeping,
    all: Mutex<HashMap<String, Arc<One>>>,
}
impl Folders {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Arc<One>>> {
        self.all.lock().unwrap_or_else(|error| error.into_inner())
    }
}
/// The folder for one other computer.
struct One {
    /// Never held for long.
    same: Mutex<Same>,
    now: Mutex<Now>,
    /// Someone here agreed to what was deleted over there.
    agreed: AtomicBool,
    over: AtomicBool,
    /// Look now.
    wake: Notify,
}
impl One {
    fn new(same: Same) -> Self {
        Self {
            same: Mutex::new(same),
            now: Mutex::default(),
            agreed: AtomicBool::new(false),
            over: AtomicBool::new(false),
            wake: Notify::new(),
        }
    }
    fn same(&self) -> MutexGuard<'_, Same> {
        self.same.lock().unwrap_or_else(|error| error.into_inner())
    }
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|error| error.into_inner())
    }
}
#[derive(Clone, Default, Serialize)]
struct Now {
    state: Step,
    /// The file that is on its way, and how many follow.
    name: Option<String>,
    left: usize,
    /// So many files were deleted over there that someone here should say so.
    held: usize,
    /// Links, and names that not every system can have.
    skipped: usize,
    problem: Option<String>,
}
#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    /// The files here are read.
    #[default]
    Reading,
    /// The computers are not connected.
    Away,
    /// No folder is chosen over there.
    Alone,
    Working,
    Same,
}
#[derive(Serialize)]
pub struct View {
    peer: String,
    folder: String,
    count: usize,
    #[serde(flatten)]
    now: Now,
}

/// Next to the settings, one file for each computer.
fn place() -> Reply<PathBuf> {
    let path = config::default_path().map_err(text)?;
    Ok(path.with_file_name("same"))
}
fn file_of(peer: &str) -> Reply<PathBuf> {
    if peer.len() != 64 || !peer.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("this is no computer".into());
    }
    Ok(place()?.join(format!("{peer}.json")))
}
/// Windows writes a whole path in a way that people and its own programs do not know.
fn shown(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
}

/// At the start: goes on with the folders of before.
pub fn start(handle: &AppHandle) {
    let handle = handle.clone();
    spawn(async move {
        let files = place().ok().and_then(|place| std::fs::read_dir(place).ok());
        for file in files.into_iter().flatten().flatten() {
            let path = file.path();
            let peer = path.file_stem().and_then(|name| name.to_str());
            let Some(peer) = peer.filter(|peer| file_of(peer).as_ref() == Ok(&path)) else {
                continue;
            };
            match Same::open(&path) {
                Ok(same) => begin(&handle, peer, same),
                Err(error) => eprintln!("cannot go on with a folder: {error}"),
            }
        }
    });
}

fn begin(handle: &AppHandle, peer: &str, same: Same) {
    same.sweep();
    let one = Arc::new(One::new(same));
    let app = handle.state::<App>();
    if let Some(before) = app.folders.all().insert(peer.to_owned(), one.clone()) {
        end(&before);
    }
    let (handle, peer) = (handle.clone(), peer.to_owned());
    spawn(async move {
        let mut there = There::default();
        while !one.over.load(Ordering::SeqCst) {
            if trust::get(&peer).is_err() {
                // Whoever is trusted again later chooses again.
                let _ = forget(&handle.state::<App>(), &peer);
                break;
            }
            let result = round(&handle, &peer, &one, &mut there).await;
            {
                let mut now = one.now();
                now.name = None;
                now.left = 0;
                match result {
                    Ok(step) => (now.state, now.problem) = (step, None),
                    Err(problem) => now.problem = Some(problem),
                }
            }
            let _ = tokio::time::timeout(LOOK, one.wake.notified()).await;
        }
    });
}
fn end(one: &One) {
    one.over.store(true, Ordering::SeqCst);
    // Its file belongs to the next one now, or is deleted.
    one.same().close();
    one.wake.notify_one();
}
fn forget(app: &App, peer: &str) -> Reply<()> {
    if let Some(one) = app.folders.all().remove(peer) {
        end(&one);
    }
    match std::fs::remove_file(file_of(peer)?) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(text(error)),
        _ => Ok(()),
    }
}

/// Looks at both sides once and does what is to do here.
async fn round(handle: &AppHandle, peer: &str, one: &Arc<One>, there: &mut There) -> Reply<Step> {
    let app = handle.state::<App>();
    let Some(connection) = app.connection(peer) else {
        return Ok(Step::Away);
    };
    let look = one.same().look();
    let scan = spawn_blocking(move || look.run()).await.map_err(text)??;
    let id = {
        let mut same = one.same();
        same.looked(scan);
        one.now().skipped = same.skipped();
        same.id().to_owned()
    };
    let list = app.folders.keeping.list(&connection, &id, there).await;
    match list {
        Err(reason) if reason == NO_FOLDER => return Ok(Step::Alone),
        Err(reason) if reason == SILENT => {
            return Err("It did not answer. It may run an older version of NEXUS".into())
        }
        Err(_) if connection.close_reason().is_some() => return Ok(Step::Away),
        list => list?,
    }
    let plan = {
        let mut same = one.same();
        same.meet(&there.folder)?;
        same.plan(&there.files)
    };
    let mut problem = (plan.blocked > 0).then(|| {
        let files = match plan.blocked {
            1 => "1 file".to_owned(),
            count => format!("{count} files"),
        };
        format!("No place here for {files} from there: something else has that name")
    });
    delete(handle, peer, one, &plan, &mut problem);
    let mut left = plan.gets.len();
    for get in &plan.gets {
        if one.over.load(Ordering::SeqCst) {
            break;
        }
        left -= 1;
        {
            let mut now = one.now();
            now.state = Step::Working;
            now.name = Some(get.path.clone());
            now.left = left;
        }
        if let Err(reason) = bring(&app, &connection, one, get).await {
            if connection.close_reason().is_some() {
                one.same().save()?;
                return Ok(Step::Away);
            }
            problem = Some(reason);
        }
    }
    one.same().save()?;
    problem.map_or(Ok(Step::Same), Err)
}

/// What was deleted over there and did not change here. Many files at once need a yes.
fn delete(handle: &AppHandle, peer: &str, one: &One, plan: &Plan, problem: &mut Option<String>) {
    let mut same = one.same();
    let agreed = one.agreed.swap(false, Ordering::SeqCst);
    if same.is_much(plan) && !agreed {
        let before = std::mem::replace(&mut one.now().held, plan.gone.len());
        if before == 0 {
            prefs::tell(handle, peer, prefs::News::Asks);
        }
        return;
    }
    one.now().held = 0;
    for path in &plan.gone {
        if let Err(reason) = same.let_go(path) {
            *problem = Some(reason);
        }
    }
    if !plan.gone.is_empty() {
        // At once. What both had last must not be older than what is here.
        if let Err(reason) = same.save() {
            *problem = Some(reason);
        }
    }
}

async fn bring(
    app: &App,
    connection: &Connection,
    one: &Arc<One>,
    get: &nexus_core::same::Get,
) -> Reply<()> {
    let (mut file, part) = one.same().part()?;
    let wanted = (&*get.path, &*get.hash, get.size);
    let keeping = &app.folders.keeping;
    let got = keeping.get(connection, wanted, &mut file, |_| {}).await;
    // Windows cannot move a file that is still open.
    drop(file);
    if let Err(reason) = got {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{}: {reason}", get.path));
    }
    one.same().put(get, &part)
}

/// Another computer asks about the folder that it keeps together with this one, or answers.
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
        let one = app.folders.all().get(&peer).cloned();
        let one = one.filter(|_| trust::get(&peer).is_ok());
        let one = || one.as_ref().ok_or_else(|| NO_FOLDER.to_owned());
        let answers = Answers {
            list: |theirs: &str| {
                let mut same = one()?.same();
                same.meet(theirs)?;
                let files = same.index();
                let files = files.ok_or("it still reads its files")?;
                Ok((same.id().to_owned(), files))
            },
            file: |path: &str, hash: &str| {
                let place = one()?.same().find(path, hash);
                let place = place.ok_or("it is not there any more")?;
                std::fs::File::open(place).map_err(text)
            },
            busy: || {
                let (hosted, outgoing) = app.control.lock().unwrap().in_use();
                hosted.is_some() || outgoing.is_some()
            },
        };
        let keeping = &app.folders.keeping;
        let _ = keeping.arrived(&connection, kind, stream, answers).await;
    });
}

#[tauri::command]
pub fn same_status(app: State<'_, App>) -> Vec<View> {
    let all = app.folders.all();
    let view = |(peer, one): (&String, &Arc<One>)| {
        let (folder, count) = {
            let same = one.same();
            (shown(same.folder()), same.count())
        };
        View {
            peer: peer.clone(),
            folder,
            count,
            now: one.now().clone(),
        }
    };
    all.iter().map(view).collect()
}

/// Asks which folder to keep the same as one over there. False if none was chosen.
#[tauri::command]
pub async fn same_choose(window: tauri::WebviewWindow, fingerprint: String) -> Reply<bool> {
    trust::get(&fingerprint).map_err(text)?;
    let (done, chosen) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Folder to keep the same")
        .pick_folder(move |folder| {
            let _ = done.send(folder);
        });
    let Ok(Some(folder)) = chosen.await else {
        return Ok(false);
    };
    let folder = folder.into_path().map_err(text)?;
    let handle = window.app_handle();
    // The one before must not write its file any more.
    forget(&handle.state::<App>(), &fingerprint)?;
    let home = handle.path().home_dir().ok();
    let same = Same::begin(&file_of(&fingerprint)?, &folder, home.as_deref())?;
    begin(handle, &fingerprint, same);
    Ok(true)
}

/// Both folders stay as they are, but no longer follow each other.
#[tauri::command]
pub fn same_stop(app: State<'_, App>, fingerprint: String) -> Reply<()> {
    forget(&app, &fingerprint)
}

/// Whether files that were deleted over there go here too, or come back there.
#[tauri::command]
pub fn same_answer(app: State<'_, App>, fingerprint: String, delete: bool) -> Reply<()> {
    let one = app.folders.all().get(&fingerprint).cloned();
    let one = one.ok_or("This folder is not kept the same any more.")?;
    if delete {
        one.agreed.store(true, Ordering::SeqCst);
    } else {
        one.same().refuse()?;
    }
    one.now().held = 0;
    one.wake.notify_one();
    Ok(())
}

/// Shows the folder, or what was moved aside in it.
#[tauri::command]
pub fn same_show(app: State<'_, App>, fingerprint: String, kept: bool) -> Reply<()> {
    let one = app.folders.all().get(&fingerprint).cloned();
    let one = one.ok_or("This folder is not kept the same any more.")?;
    let path = {
        let same = one.same();
        match kept {
            true => same.kept(),
            false => same.folder().to_owned(),
        }
    };
    if !path.is_dir() {
        return Err(match kept {
            true => "Nothing was replaced or deleted yet.".into(),
            false => "The folder is not there. Is its disk missing?".to_owned(),
        });
    }
    let program = match cfg!(windows) {
        true => "explorer",
        false => "/usr/bin/open",
    };
    let opened = std::process::Command::new(program)
        .arg(shown(&path))
        .spawn();
    opened.map(drop).map_err(text)
}
