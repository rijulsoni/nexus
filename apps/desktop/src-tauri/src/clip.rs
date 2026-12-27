//! Sharing copied text, pictures and files with connected computers. Off until the user turns it on,
//! and they go only to a computer where it is on as well. Nothing is kept, logged or shown here.
#[cfg(any(target_os = "macos", windows))]
use crate::{camera, files};
use crate::{text, App, Reply};
use nexus_transport::{clip::Sharing, control::Connection};
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub struct Clip {
    sharing: Sharing,
    /// Present while sharing is on or copies are kept. Cleared to end the thread that watches.
    watching: Mutex<Option<Arc<AtomicBool>>>,
}

impl Clip {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    pub fn is_on(&self) -> bool {
        self.sharing.is_on()
    }
}

#[derive(Serialize)]
pub struct View {
    supported: bool,
    on: bool,
    /// The last copies are kept here.
    keeping: bool,
    /// Why macOS keeps this program from reading copied text: "asks" or "denied".
    blocked: Option<&'static str>,
    partners: Vec<String>,
}

#[tauri::command]
pub fn clip_status(app: State<'_, App>) -> View {
    let on = app.clip.sharing.is_on();
    let keeping = app.chosen.now().copies;
    View {
        supported: cfg!(any(target_os = "macos", windows)),
        on,
        keeping,
        blocked: if on || keeping { live::blocked() } else { None },
        partners: app.clip.sharing.partners(),
    }
}

#[tauri::command]
pub fn clip_set(handle: AppHandle, app: State<'_, App>, on: bool) -> Reply<()> {
    if on && !cfg!(any(target_os = "macos", windows)) {
        return Err("Sharing the clipboard works only on macOS and Windows.".into());
    }
    if app.clip.sharing.is_on() == on {
        return Ok(());
    }
    app.clip.sharing.set(on);
    if !on {
        crate::files::forget_copy(&handle);
    }
    settle(&handle);
    Ok(())
}
/// Watches what is copied for as long as it is shared or kept.
pub fn settle(handle: &AppHandle) {
    let app = handle.state::<App>();
    let wanted = app.clip.sharing.is_on() || app.chosen.now().copies;
    let mut watching = app.clip.watching.lock().unwrap();
    if watching.is_some() == wanted {
        return;
    }
    if let Some(running) = watching.take() {
        running.store(false, Ordering::SeqCst);
    }
    if wanted {
        let run = Arc::new(AtomicBool::new(true));
        *watching = Some(run.clone());
        let sharing = app.clip.sharing.clone();
        let handle = handle.clone();
        std::thread::spawn(move || live::watch(&handle, &sharing, &run));
    }
}

/// Open the macOS settings page where reading copied text is allowed.
#[tauri::command]
pub async fn open_paste_settings() -> Reply<()> {
    let page =
        "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Pasteboard";
    let status = std::process::Command::new("/usr/bin/open")
        .arg(page)
        .status()
        .map_err(text)?;
    if status.success() {
        Ok(())
    } else {
        Err("Open System Settings, then Privacy & Security.".into())
    }
}

pub use live::welcome;

#[cfg(not(any(target_os = "macos", windows)))]
mod live {
    use super::*;
    pub fn blocked() -> Option<&'static str> {
        None
    }
    pub fn watch(_: &AppHandle, _: &Sharing, _: &AtomicBool) {}
    pub fn welcome(_: &AppHandle, _: String, _: Connection) {}
}

#[cfg(any(target_os = "macos", windows))]
mod live {
    use super::*;
    use nexus_platform::{
        clip::{self as board, ClipAccess},
        screen_locked,
    };
    use nexus_transport::{about, clip::Copied, trust};
    use std::time::Duration;
    use tauri::async_runtime::spawn;

    const LOOK: Duration = Duration::from_millis(250);

    pub fn blocked() -> Option<&'static str> {
        match board::access() {
            ClipAccess::Asks => Some("asks"),
            ClipAccess::Denied => Some("denied"),
            ClipAccess::Allowed | ClipAccess::Untried => None,
        }
    }

    /// Runs on a thread of its own, because reading waits while macOS asks the user.
    pub fn watch(handle: &AppHandle, sharing: &Sharing, run: &AtomicBool) {
        // What was copied before sharing began stays here.
        let mut seen = board::version();
        if board::access() == ClipAccess::Untried {
            // Lets macOS ask now, while the user looks at the switch. The text is dropped.
            let _ = board::read();
        }
        while run.load(Ordering::SeqCst) {
            std::thread::sleep(LOOK);
            let version = board::version();
            if version == seen {
                continue;
            }
            seen = version;
            // Reading now would make macOS ask after every single copy.
            if board::is_ours(version) || blocked().is_some() {
                continue;
            }
            let app = handle.state::<App>();
            let shared = sharing.is_on();
            if shared {
                files::forget_copy(handle);
            }
            // With files come their names as text and a picture of what they look like.
            if let Some(paths) = board::read_files() {
                if shared && sharing.is_on() {
                    files::copied(handle, sharing.partners(), paths);
                }
                continue;
            }
            // Programs often add a picture of the text, which is not what people mean.
            let text = board::read().filter(|text| !text.is_empty());
            let picture = if text.is_none() && shared {
                board::read_picture()
            } else {
                None
            };
            if !run.load(Ordering::SeqCst) {
                return;
            }
            if let Some(text) = text {
                if app.chosen.now().copies {
                    app.copies.add(&text);
                }
                // Not if it was turned on or off while macOS asked.
                if shared && sharing.is_on() {
                    sharing.copied(&text);
                }
            } else if let Some(picture) = picture.filter(|_| sharing.is_on()) {
                sharing.copied_picture(picture);
            }
        }
    }

    /// Share with the computer at the other end for as long as it stays connected.
    pub fn welcome(handle: &AppHandle, peer: String, connection: Connection) {
        let sharing = handle.state::<App>().clip.sharing.clone();
        let handle = handle.clone();
        crate::versions::met(&handle, &connection);
        spawn(async move {
            let allowed = || trust::get(&peer).is_ok() && !screen_locked();
            let write = |copied| match copied {
                Copied::Text(text) => drop(board::write(&text)),
                // Unpacking a large one takes a moment.
                Copied::Picture(png) => {
                    std::thread::spawn(move || board::write_picture(&png));
                }
            };
            let pictures = camera::follow(&handle, peer.clone(), connection.clone());
            let other = |kind, stream| {
                if kind == nexus_transport::camera::KIND {
                    // Fails only when the app ends.
                    let _ = pictures.send(stream);
                    return;
                }
                if [about::KIND, about::BATTERY].contains(&kind) {
                    return crate::versions::heard(&handle, &connection, kind, stream);
                }
                if kind == nexus_transport::mic::KIND {
                    return crate::mic::arrived(&handle, peer.clone(), &connection, stream);
                }
                if nexus_transport::browse::KINDS.contains(&kind) {
                    return files::asked(&handle, peer.clone(), &connection, kind, stream);
                }
                if nexus_transport::same::KINDS.contains(&kind) {
                    return crate::same::asked(&handle, peer.clone(), &connection, kind, stream);
                }
                if nexus_transport::speed::KINDS.contains(&kind) {
                    if trust::get(&peer).is_ok() {
                        let speed = handle.state::<App>().files.speed.clone();
                        let from = connection.clone();
                        spawn(async move { speed.arrived(&from, kind, stream).await });
                    }
                    return;
                }
                let transfers = handle.state::<App>().files.transfers.clone();
                let from = connection.clone();
                let offer = async move { transfers.arrived(&from, kind, stream).await };
                files::arrived(&handle, peer.clone(), offer);
            };
            sharing.run(&peer, &connection, allowed, write, other).await;
        });
    }
}
