//! What the user chose in the settings, and the notes from the system that go with it: who
//! connected, sees this screen or wrote, while they look at something else.
use crate::{text, App, Reply};
use nexus_core::{
    config,
    prefs::{Prefs, IDLE},
};
use nexus_platform::notify;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn, AppHandle, Manager, State};

/// The same news about the same computer is left out for this long.
const QUIET: Duration = Duration::from_secs(300);
/// The same for messages, which people wait for.
const QUIET_WRITING: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Chosen {
    prefs: Mutex<Option<Prefs>>,
    told: Mutex<HashMap<(String, News), Instant>>,
}
impl Chosen {
    pub fn now(&self) -> Prefs {
        let mut prefs = self.prefs.lock().unwrap();
        let read = || file().map(|path| Prefs::load(&path)).unwrap_or_default();
        prefs.get_or_insert_with(read).clone()
    }
    /// Whether that was not said a moment ago.
    fn is_new(&self, peer: &str, news: News) -> bool {
        let quiet = match news {
            News::Wrote => QUIET_WRITING,
            _ => QUIET,
        };
        let mut told = self.told.lock().unwrap();
        told.retain(|_, at| at.elapsed() < QUIET);
        let key = (peer.to_owned(), news);
        if told.get(&key).is_some_and(|at| at.elapsed() < quiet) {
            return false;
        }
        told.insert(key, Instant::now());
        true
    }
}

fn file() -> Reply<PathBuf> {
    let path = config::default_path().map_err(text)?;
    Ok(path.with_file_name("settings.json"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum News {
    Connected,
    Watching,
    Seeing,
    Controlling,
    Wrote,
    /// Files in the folder that both keep wait for an answer here.
    Asks,
}
impl News {
    fn text(self) -> &'static str {
        match self {
            Self::Connected => "Connected to this computer",
            Self::Watching => "Sees the screen of this computer and can use it",
            Self::Seeing => "Sees the screen of this computer",
            Self::Controlling => "Uses the keyboard and mouse of this computer",
            // Not what, because anyone may stand in front of a locked screen.
            Self::Wrote => "Wrote you a message",
            Self::Asks => "Many files were deleted there. NEXUS asks what to do here",
        }
    }
}

/// Clicking a note opens the window.
pub fn start(handle: &AppHandle) {
    let handle = handle.clone();
    notify::start(move || {
        let there = handle.clone();
        let _ = handle.run_on_main_thread(move || crate::show(&there));
    });
}

/// Says so, unless the user does not want that or has NEXUS in front of them.
pub fn tell(handle: &AppHandle, peer: &str, news: News) {
    let (handle, peer) = (handle.clone(), peer.to_owned());
    spawn(async move {
        let app = handle.state::<App>();
        let windows = handle.webview_windows();
        let seen = |window: &tauri::WebviewWindow| window.is_focused().unwrap_or(false);
        if !app.chosen.now().notify || windows.values().any(seen) {
            return;
        }
        if app.chosen.is_new(&peer, news) {
            notify::say(&crate::history::name_of(&app, &peer), news.text());
        }
    });
}

#[tauri::command]
pub async fn prefs(app: State<'_, App>) -> Reply<Prefs> {
    Ok(app.chosen.now())
}

#[tauri::command]
pub async fn prefs_set(app: State<'_, App>, prefs: Prefs) -> Reply<()> {
    if prefs.idle != 0 && !IDLE.contains(&prefs.idle) {
        return Err("this is no time to choose".into());
    }
    prefs.save(&file()?).map_err(text)?;
    *app.chosen.prefs.lock().unwrap() = Some(prefs);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_news_is_told_once() {
        let chosen = Chosen::default();
        assert!(chosen.is_new("a", News::Connected));
        assert!(!chosen.is_new("a", News::Connected));
        assert!(chosen.is_new("b", News::Connected));
        assert!(chosen.is_new("a", News::Wrote));
        assert!(!chosen.is_new("a", News::Wrote));
    }
}
