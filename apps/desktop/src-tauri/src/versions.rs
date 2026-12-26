//! Which version of NEXUS the connected computers run, and on what system. Control and the screen
//! need the same one on both sides. Also their network cards, with which they can be woken, and how
//! full their batteries are.
use crate::App;
use nexus_transport::{
    about::{self, About, Battery},
    control::Connection,
    wake::{self, Card},
};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn, AppHandle, Manager};

/// A version that says nothing for so long is from before they said anything.
const PATIENCE: Duration = Duration::from_secs(5);

/// By the number of the connection.
#[derive(Default)]
pub struct Versions(Mutex<HashMap<usize, Met>>);
struct Met {
    since: Instant,
    about: Option<About>,
    cards: Vec<Card>,
    battery: Option<Battery>,
}
/// How often to look at the battery here.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const LOOK: Duration = Duration::from_secs(60);

/// A battery, for the page.
#[derive(Clone, serde::Serialize)]
pub struct Charge {
    percent: u8,
    plugged: bool,
}

impl Versions {
    pub fn cards(&self, connection: &Connection) -> Vec<String> {
        let all = self.0.lock().unwrap();
        let met = all.get(&connection.stable_id());
        met.map_or(Vec::new(), |met| met.cards.iter().map(written).collect())
    }

    pub fn battery(&self, connection: &Connection) -> Option<Charge> {
        let all = self.0.lock().unwrap();
        let battery = all.get(&connection.stable_id())?.battery?;
        Some(Charge {
            percent: battery.percent,
            plugged: battery.plugged,
        })
    }

    /// How the version at the other end compares, unless it is the same or not known yet, and the
    /// system there.
    pub fn of(&self, connection: &Connection) -> (Option<&'static str>, Option<&'static str>) {
        self.0
            .lock()
            .unwrap()
            .get(&connection.stable_id())
            .map_or((None, None), |met| {
                view(met.about, met.since.elapsed() > PATIENCE)
            })
    }
}

fn view(about: Option<About>, late: bool) -> (Option<&'static str>, Option<&'static str>) {
    use nexus_control::habits::System;
    use std::cmp::Ordering;
    let Some(about) = about else {
        // It may still fit.
        return (late.then_some("silent"), None);
    };
    let version = match about.compared() {
        Ordering::Less => Some("older"),
        Ordering::Equal => None,
        Ordering::Greater => Some("newer"),
    };
    let system = about.system.map(|system| match system {
        System::Mac => "mac",
        System::Windows => "windows",
    });
    (version, system)
}

fn written(card: &Card) -> String {
    card.map(|byte| format!("{byte:02x}")).join(":")
}
fn parsed(text: &str) -> Option<Card> {
    let mut parts = text.split(':').map(|part| u8::from_str_radix(part, 16));
    let mut card = [0; 6];
    for byte in &mut card {
        *byte = parts.next()?.ok()?;
    }
    (parts.next().is_none() && wake::real(&card)).then_some(card)
}

/// Ask a computer in this network that sleeps to wake up. It does not answer that.
#[tauri::command]
pub async fn wake(cards: Vec<String>) -> crate::Reply<()> {
    let cards: Vec<Card> = cards.iter().filter_map(|card| parsed(card)).collect();
    if cards.is_empty() {
        return Err("Connect to it once first, so that NEXUS knows how to wake it.".into());
    }
    wake::wake(&cards).await.map_err(crate::text)
}

fn own_cards() -> Vec<Card> {
    #[cfg(any(target_os = "macos", windows))]
    return nexus_platform::cards();
    #[cfg(not(any(target_os = "macos", windows)))]
    Vec::new()
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn own_battery() -> Option<Battery> {
    #[cfg(any(target_os = "macos", windows))]
    return nexus_platform::battery().map(|(percent, plugged)| Battery { percent, plugged });
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

/// Tells how full the battery here is, and again whenever that has changed.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
async fn keep_telling(connection: &Connection) {
    let mut told = None;
    loop {
        let now = tokio::task::spawn_blocking(own_battery).await;
        let now = now.ok().flatten();
        if let Some(battery) = now.filter(|_| now != told) {
            if about::tell_battery(connection, battery).await.is_ok() {
                told = now;
            }
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// A connection opened: tells the other computer about this one, and waits to hear from it.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn met(handle: &AppHandle, connection: &Connection) {
    let (handle, connection) = (handle.clone(), connection.clone());
    let id = connection.stable_id();
    let met = Met {
        since: Instant::now(),
        about: None,
        cards: Vec::new(),
        battery: None,
    };
    let app = handle.state::<App>();
    app.versions.0.lock().unwrap().insert(id, met);
    spawn(async move {
        // If it cannot be told, the connection is about to end.
        let cards = tokio::task::spawn_blocking(own_cards).await;
        let _ = about::tell(&connection, About::here(), &cards.unwrap_or_default()).await;
        tokio::select! {
            _ = keep_telling(&connection) => {}
            _ = connection.closed() => {}
        }
        let app = handle.state::<App>();
        app.versions.0.lock().unwrap().remove(&id);
    });
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn heard(
    handle: &AppHandle,
    connection: &Connection,
    kind: u8,
    mut stream: nexus_transport::mic::Stream,
) {
    let (handle, id) = (handle.clone(), connection.stable_id());
    spawn(async move {
        let app = handle.state::<App>();
        if kind == about::BATTERY {
            let battery = about::read_battery(&mut stream).await;
            if let Some(met) = app.versions.0.lock().unwrap().get_mut(&id) {
                met.battery = battery.or(met.battery);
            }
            return;
        }
        let about = about::read(&mut stream).await;
        let mut all = app.versions.0.lock().unwrap();
        if let (Some(met), Some((about, cards))) = (all.get_mut(&id), about) {
            met.about = Some(about);
            met.cards = cards;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_written_and_read() {
        let card = [0xa8, 0, 2, 3, 4, 0x5f];
        assert_eq!(written(&card), "a8:00:02:03:04:5f");
        assert_eq!(parsed(&written(&card)), Some(card));
        for wrong in [
            "",
            "a8:00",
            "ff:ff:ff:ff:ff:ff",
            "a8:00:02:03:04:5f:01",
            "a8:0:x:3:4:5",
        ] {
            assert_eq!(parsed(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_a_version_that_differs_is_named() {
        let here = About::here();
        let system = here
            .system
            .map(|_| if cfg!(windows) { "windows" } else { "mac" });
        assert_eq!(view(Some(here), true), (None, system));
        for (version, wanted) in [(here.version - 1, "older"), (here.version + 1, "newer")] {
            let about = About { version, ..here };
            assert_eq!(view(Some(about), false).0, Some(wanted));
        }
        assert_eq!(view(None, false), (None, None));
        assert_eq!(view(None, true), (Some("silent"), None));
    }
}
