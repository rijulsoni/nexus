//! Notes what other computers and phones do with this one, for the page that shows it.
use crate::{prefs, text, App, Reply};
use nexus_core::{
    config,
    history::{Entry, History, Names, What},
};
use nexus_phone::{Did, Power};
use nexus_transport::control::Connection;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tauri::{async_runtime::spawn, AppHandle, Manager, State};

/// A connection that is back within this time was never gone, as far as people care.
const BLINK: Duration = Duration::from_secs(60);
/// Looking from folder to folder is one visit.
const VISIT: Duration = Duration::from_secs(600);

/// Phones have no fingerprint, only the name they give themselves.
const PHONE: &str = "phone:";

#[derive(Default)]
pub struct Notes {
    file: OnceLock<Option<History>>,
    met: Mutex<HashMap<String, Met>>,
    looked: Mutex<HashMap<String, Instant>>,
}
/// The connections with one computer.
#[derive(Default)]
struct Met {
    open: usize,
    /// It is noted as connected.
    noted: bool,
    /// Changes whenever one opens or closes.
    turn: u64,
}
impl Met {
    /// Whether that is news.
    fn opened(&mut self) -> bool {
        self.open += 1;
        self.turn += 1;
        !std::mem::replace(&mut self.noted, true)
    }
    /// The turn to come back with after a while, if it was the last one.
    fn closed(&mut self) -> Option<u64> {
        self.open = self.open.saturating_sub(1);
        self.turn += 1;
        (self.open == 0).then_some(self.turn)
    }
    /// Whether it stayed away since.
    fn gone(&mut self, turn: u64) -> bool {
        self.turn == turn && std::mem::take(&mut self.noted)
    }
}

impl Notes {
    fn file(&self) -> Option<&History> {
        let open = || {
            let path = config::default_path().ok()?;
            Some(History::new(path.with_file_name("history.jsonl")))
        };
        self.file.get_or_init(open).as_ref()
    }
}

/// What the user calls that computer, or how the phone calls itself.
fn known_as(app: &App, peer: &str) -> Option<String> {
    match peer.strip_prefix(PHONE) {
        Some(phone) => Some(phone.to_owned()),
        None => app.names.lock().unwrap().get(peer).cloned(),
    }
}
/// The same to show, which is never empty.
pub fn name_of(app: &App, peer: &str) -> String {
    let name = known_as(app, peer).unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    match name.trim() {
        "" => "An unnamed computer".into(),
        name => name.to_owned(),
    }
}

fn now() -> u64 {
    UNIX_EPOCH.elapsed().unwrap_or_default().as_secs()
}

pub fn note(handle: &AppHandle, peer: &str, what: What) {
    match what {
        What::Watching => prefs::tell(handle, peer, prefs::News::Watching),
        What::Seeing => prefs::tell(handle, peer, prefs::News::Seeing),
        What::Controlling => prefs::tell(handle, peer, prefs::News::Controlling),
        _ => {}
    }
    note_at(handle, peer, what, now());
}
/// Without telling whoever is here.
pub fn note_quietly(handle: &AppHandle, peer: &str, what: What) {
    note_at(handle, peer, what, now());
}
fn note_at(handle: &AppHandle, peer: &str, what: What, at: u64) {
    let app = handle.state::<App>();
    let entry = Entry {
        at,
        peer: peer.to_owned(),
        name: known_as(&app, peer).unwrap_or_default(),
        what,
    };
    if let Some(Err(error)) = app.history.file().map(|file| file.note(&entry)) {
        eprintln!("cannot write the history: {error}");
    }
}

/// A connection opened, whichever side did it.
pub fn met(handle: &AppHandle, peer: &str, connection: &Connection) {
    came(handle, peer, connection.side().is_server());
    let (handle, peer, connection) = (handle.clone(), peer.to_owned(), connection.clone());
    spawn(async move {
        connection.closed().await;
        left(&handle, &peer);
    });
}

/// A phone did something here.
pub fn phone(handle: &AppHandle, name: &str, did: Did) {
    let peer = format!("{PHONE}{name}");
    let one = |file| Names::new(vec![file]);
    let what = match did {
        Did::Connect => return came(handle, &peer, true),
        Did::Disconnect => return left(handle, &peer),
        Did::Look => What::Watching,
        Did::LookAway => What::Unwatched,
        Did::Send(file) => What::Got(one(file)),
        Did::Get(file) => What::Sent(one(file)),
        Did::Take(file) => What::Took(one(file)),
        Did::Browse => return looked(handle, &peer),
        Did::Power(Power::Lock) => What::Locked,
        Did::Power(Power::Sleep) => What::Slept,
        Did::Power(Power::Restart) => What::Restarted,
    };
    note(handle, &peer, what);
}

/// `theirs` if the other side did it. Whoever pressed Connect here knows.
fn came(handle: &AppHandle, peer: &str, theirs: bool) {
    let app = handle.state::<App>();
    let news = {
        let mut all = app.history.met.lock().unwrap();
        all.entry(peer.to_owned()).or_default().opened()
    };
    if news {
        note(handle, peer, What::Connected);
        if theirs {
            prefs::tell(handle, peer, prefs::News::Connected);
        }
    }
}

/// It is noted only once it stays away, with the time at which it left.
fn left(handle: &AppHandle, peer: &str) {
    let at = now();
    let turn = {
        let app = handle.state::<App>();
        let mut all = app.history.met.lock().unwrap();
        all.get_mut(peer).and_then(Met::closed)
    };
    let Some(turn) = turn else { return };
    let (handle, peer) = (handle.clone(), peer.to_owned());
    spawn(async move {
        tokio::time::sleep(BLINK).await;
        let gone = {
            let app = handle.state::<App>();
            let mut all = app.history.met.lock().unwrap();
            all.get_mut(&peer).is_some_and(|met| met.gone(turn))
        };
        if gone {
            note_at(&handle, &peer, What::Disconnected, at);
        }
    });
}

/// NEXUS ends, and every connection with it.
pub fn end(handle: &AppHandle) {
    let met = std::mem::take(&mut *handle.state::<App>().history.met.lock().unwrap());
    for (peer, _) in met.iter().filter(|(_, met)| met.noted) {
        note(handle, peer, What::Disconnected);
    }
}

/// It looks into a folder here.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn looked(handle: &AppHandle, peer: &str) {
    let app = handle.state::<App>();
    let before = {
        let mut all = app.history.looked.lock().unwrap();
        all.insert(peer.to_owned(), Instant::now())
    };
    if before.is_none_or(|before| before.elapsed() > VISIT) {
        note(handle, peer, What::Looked);
    }
}

/// Async, so that a slow disk does not hold up the window.
#[tauri::command]
pub async fn history(app: State<'_, App>) -> Reply<Vec<Entry>> {
    let file = app.history.file();
    file.map_or(Ok(Vec::new()), |file| file.read().map_err(text))
}

#[tauri::command]
pub async fn history_clear(app: State<'_, App>) -> Reply<()> {
    let file = app.history.file();
    file.map_or(Ok(()), |file| file.clear().map_err(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_that_blinks_is_noted_once() {
        let mut met = Met::default();
        assert!(met.opened());
        // Both sides can open one.
        assert!(!met.opened());
        assert_eq!(met.closed(), None);
        let away = met.closed().unwrap();
        assert!(!met.opened());
        assert!(!met.gone(away));
        let away = met.closed().unwrap();
        assert!(met.gone(away) && !met.gone(away));
        assert!(met.opened());
    }
}
