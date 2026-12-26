//! Messages between the people at two connected computers. They stay in memory until NEXUS is
//! closed, are never written to a disk, and a link in one opens only when someone presses it.
use crate::{prefs, App, Reply};
use nexus_transport::trust;
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State};

/// How many messages are kept, of all computers.
const KEPT: usize = 300;
/// How many one computer may write in this time.
const MOST: usize = 20;
const WHILE: Duration = Duration::from_secs(10);

#[derive(Clone, Serialize)]
pub struct Message {
    id: u64,
    peer: String,
    /// Written here.
    mine: bool,
    text: String,
    /// Seconds since 1970.
    at: u64,
}
#[derive(Default)]
pub struct Talk(Mutex<Said>);
#[derive(Default)]
struct Said {
    last: u64,
    messages: VecDeque<Message>,
    /// Who wrote when.
    lately: Vec<(String, Instant)>,
}
impl Talk {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}
impl Said {
    fn add(&mut self, peer: &str, mine: bool, text: String) {
        self.last += 1;
        self.messages.push_back(Message {
            id: self.last,
            peer: peer.to_owned(),
            mine,
            text,
            at: UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
        });
        if self.messages.len() > KEPT {
            self.messages.pop_front();
        }
    }
    fn take(&mut self, peer: &str, text: String) -> Reply<()> {
        self.lately.retain(|(_, at)| at.elapsed() < WHILE);
        if self.lately.iter().filter(|(who, _)| who == peer).count() >= MOST {
            return Err("these are too many messages at once".into());
        }
        self.lately.push((peer.to_owned(), Instant::now()));
        self.add(peer, false, text);
        Ok(())
    }
}

/// Another computer wrote.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn arrived(handle: &AppHandle, peer: &str, text: String) -> Reply<()> {
    if trust::get(peer).is_err() {
        return Err("that computer is not paired any more".into());
    }
    handle.state::<App>().talk.said().take(peer, text)?;
    prefs::tell(handle, peer, prefs::News::Wrote);
    Ok(())
}

#[tauri::command]
pub async fn talk_send(app: State<'_, App>, fingerprint: String, text: String) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let text = app.files.browsing.write(&connection, &text).await?;
    app.talk.said().add(&fingerprint, true, text);
    Ok(())
}

/// The latest message from elsewhere.
#[tauri::command]
pub fn talk_news(app: State<'_, App>) -> Option<Message> {
    let said = app.talk.said();
    let latest = said.messages.iter().rev().find(|message| !message.mine);
    latest.cloned()
}

/// All with that computer, the oldest first.
#[tauri::command]
pub fn talk_all(app: State<'_, App>, fingerprint: String) -> Vec<Message> {
    let said = app.talk.said();
    let ours = said.messages.iter().filter(|one| one.peer == fingerprint);
    ours.cloned().collect()
}

/// Opens a link in the browser, once someone here pressed it.
#[tauri::command]
pub async fn talk_open(link: String) -> Reply<()> {
    nexus_platform::link::open(&link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_can_flood_the_other_side() {
        let mut said = Said::default();
        for _ in 0..MOST {
            said.take("a", "hello".into()).unwrap();
        }
        assert!(said.take("a", "hello".into()).is_err());
        said.take("b", "hello".into()).unwrap();
        for _ in 0..KEPT {
            said.add("a", true, "mine".into());
        }
        assert_eq!(said.messages.len(), KEPT);
        assert_eq!(said.last as usize, MOST + 1 + KEPT);
    }
}
