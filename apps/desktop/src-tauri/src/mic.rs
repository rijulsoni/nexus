//! What the microphone of this computer hears, on another one, and the other way round. Only
//! someone at the computer with the microphone can turn it on, and nothing is played before
//! someone at the other one wants it. Nothing is kept. With a virtual cable, which the user
//! installs, other programs can use what arrives as their microphone.
use crate::{camera::Named, App, Reply};
use nexus_transport::{control::Connection, mic::Stream};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard};
use tauri::{async_runtime::spawn, AppHandle, Manager, State};
use tokio::sync::oneshot;

#[cfg(any(target_os = "macos", windows))]
use nexus_platform::Player;
/// Other systems play nothing.
#[cfg(not(any(target_os = "macos", windows)))]
struct Player;
#[cfg(not(any(target_os = "macos", windows)))]
impl Player {
    fn start(_: Option<&str>) -> Result<Self, String> {
        Err("this works only on a Mac or a PC".into())
    }
    fn add(&self, _: &[u8]) {}
}

/// Sound that waits to be sent, in pieces of about ten milliseconds. What finds no room is left
/// out, because late sound is worse than none.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const ROOM: usize = 20;

#[derive(Default)]
pub struct Mic(Mutex<Now>);
#[derive(Default)]
struct Now {
    last: u64,
    outgoing: Option<Outgoing>,
    incoming: Option<Incoming>,
    /// Why the microphone went off by itself.
    note: Option<Note>,
}
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Outgoing {
    id: u64,
    peer: String,
    stop: oneshot::Sender<()>,
}
struct Incoming {
    id: u64,
    peer: String,
    way: Way,
    player: Option<Player>,
    /// Ends it when dropped.
    _stop: oneshot::Sender<()>,
}
/// What happens to the sound that arrives.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    #[default]
    Off,
    Speakers,
    /// Into the virtual cable, for other programs.
    Cable,
}
#[derive(Clone, Serialize)]
struct Note {
    peer: String,
    text: String,
}
#[derive(Serialize)]
pub struct View {
    supported: bool,
    outgoing: Option<String>,
    incoming: Option<String>,
    way: Way,
    note: Option<Note>,
}

impl Mic {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[tauri::command]
pub fn mic_status(app: State<'_, App>) -> View {
    let now = app.mic.now();
    View {
        supported: cfg!(any(target_os = "macos", windows)),
        outgoing: now.outgoing.as_ref().map(|now| now.peer.clone()),
        incoming: now.incoming.as_ref().map(|now| now.peer.clone()),
        way: now.incoming.as_ref().map_or(Way::Off, |now| now.way),
        note: now.note.clone(),
    }
}

/// Play what arrives, or stop that. For the cable it returns the microphone to choose in other
/// programs, or nothing if there is no cable on this computer.
#[tauri::command]
pub async fn mic_use(app: AppHandle, way: Way) -> Reply<Option<String>> {
    let id = {
        let state = app.state::<App>();
        let mut now = state.mic.now();
        let Some(incoming) = &mut now.incoming else {
            return Err("The microphone is off.".into());
        };
        incoming.player = None;
        incoming.way = Way::Off;
        incoming.id
    };
    // The system may take a moment for these.
    let start = move || -> Reply<(Option<Player>, Option<String>)> {
        let cable = match way {
            Way::Off => return Ok((None, None)),
            Way::Speakers => None,
            Way::Cable => match find_cable() {
                None => return Ok((None, None)),
                cable => cable,
            },
        };
        let (cable, name) = cable.unzip();
        Ok((Some(Player::start(cable.as_deref())?), name))
    };
    let started = tokio::task::spawn_blocking(start).await;
    let (player, name) = started.map_err(crate::text)??;
    let state = app.state::<App>();
    let mut now = state.mic.now();
    if let Some(incoming) = now.incoming.as_mut().filter(|now| now.id == id) {
        if player.is_some() {
            incoming.way = way;
        }
        incoming.player = player;
    }
    Ok(name)
}
fn find_cable() -> Option<(String, String)> {
    #[cfg(any(target_os = "macos", windows))]
    return nexus_platform::cable();
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

/// Opens the page of a virtual cable in the browser. NEXUS installs nothing.
#[tauri::command]
pub async fn mic_cable_page() -> Reply<()> {
    #[cfg(target_os = "macos")]
    let (open, page) = ("/usr/bin/open", "https://existential.audio/blackhole/");
    #[cfg(not(target_os = "macos"))]
    let (open, page) = ("explorer", "https://vb-audio.com/Cable/");
    let opened = std::process::Command::new(open).arg(page).spawn();
    opened.map(drop).map_err(crate::text)
}

/// Turn away the microphone of the other computer.
#[tauri::command]
pub fn mic_decline(app: State<'_, App>) {
    app.mic.now().incoming = None;
}

#[tauri::command]
pub fn mic_stop(app: State<'_, App>) {
    if let Some(outgoing) = app.mic.now().outgoing.take() {
        let _ = outgoing.stop.send(());
    }
}

/// The microphones of this computer, the usual one first. Turns none on.
#[tauri::command]
pub async fn mic_list() -> Reply<Vec<Named>> {
    #[cfg(any(target_os = "macos", windows))]
    // Asking takes a moment, and on Windows it needs a thread that nothing else has set up.
    let all = std::thread::spawn(nexus_platform::mics).join();
    #[cfg(not(any(target_os = "macos", windows)))]
    let all = Ok::<_, ()>(Vec::new());
    let all = all.map_err(|_| "The microphones could not be listed.")?;
    let named = |(id, name)| Named { id, name };
    Ok(all.into_iter().map(named).collect())
}

#[cfg(not(any(target_os = "macos", windows)))]
#[tauri::command]
pub async fn mic_start(_: AppHandle, _: String, _: Option<String>, _: bool) -> Reply<()> {
    Err("Sharing the microphone works only on a Mac or a PC.".into())
}

/// macOS asks the user once. Windows has a setting instead, and says no when it starts.
#[cfg(target_os = "macos")]
async fn allowed() -> Reply<()> {
    let (tell, told) = oneshot::channel();
    let tell = Mutex::new(Some(tell));
    nexus_platform::ask_for_microphone(move |granted| {
        if let Some(tell) = tell.lock().unwrap().take() {
            let _ = tell.send(granted);
        }
    });
    if told.await.unwrap_or(false) {
        return Ok(());
    }
    let _ = crate::open_privacy("Privacy_Microphone");
    Err("Allow NEXUS to use the microphone in System Settings, then try again.".into())
}

/// Turn a microphone of this computer on for a connected one. Without `mic` it is the usual one.
/// `clean` takes steady noise out before anything is sent.
#[cfg(any(target_os = "macos", windows))]
#[tauri::command]
pub async fn mic_start(
    app: AppHandle,
    fingerprint: String,
    mic: Option<String>,
    clean: bool,
) -> Reply<()> {
    use std::time::Duration;
    use tokio::sync::mpsc;
    #[cfg(target_os = "macos")]
    allowed().await?;
    let state = app.state::<App>();
    let connection = state
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    let (stop, stopped) = oneshot::channel();
    let id = {
        let mut now = state.mic.now();
        if now.outgoing.is_some() {
            return Err("The microphone is already on.".into());
        }
        now.last += 1;
        now.note = None;
        now.outgoing = Some(Outgoing {
            id: now.last,
            peer: fingerprint.clone(),
            stop,
        });
        now.last
    };
    let handle = app.clone();
    spawn(async move {
        let (give, sounds) = mpsc::channel(ROOM);
        let (fail, failed) = mpsc::channel(1);
        let quiet = clean.then(|| Mutex::new(nexus_core::quiet::Quiet::default()));
        let hear = move |sound: Result<Vec<u8>, String>| match sound {
            Ok(sound) => {
                let sound = match &quiet {
                    Some(quiet) => quiet.lock().unwrap().add(&sound),
                    None => sound,
                };
                if !sound.is_empty() {
                    let _ = give.try_send(Ok(sound));
                }
            }
            Err(reason) => drop(fail.try_send(reason)),
        };
        // Turning it on takes a moment.
        let start = move || nexus_platform::MicShare::start(mic.as_deref(), hear);
        let share = tokio::task::spawn_blocking(start).await;
        let share = share.map_err(crate::text).and_then(|share| share);
        let forbidden = async {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if nexus_transport::trust::get(&fingerprint).is_err() {
                    return "it is not trusted any more";
                }
                if nexus_platform::screen_locked() {
                    return "this computer was locked";
                }
            }
        };
        let mut failed = failed;
        let why = match &share {
            Err(reason) => Some(reason.clone()),
            Ok(_) => tokio::select! {
                result = nexus_transport::mic::send(&connection, sounds) => result.err(),
                Some(reason) = failed.recv() => Some(reason),
                why = forbidden => Some(why.to_owned()),
                _ = stopped => None,
            },
        };
        // The microphone goes off now.
        let _ = tokio::task::spawn_blocking(move || drop(share)).await;
        let app = handle.state::<App>();
        let mut now = app.mic.now();
        now.outgoing.take_if(|outgoing| outgoing.id == id);
        now.note = why.map(|text| Note {
            peer: fingerprint.clone(),
            text,
        });
    });
    Ok(())
}

/// Takes the stream of a microphone that was turned on at another computer.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn arrived(handle: &AppHandle, peer: String, connection: &Connection, mut stream: Stream) {
    let handle = handle.clone();
    let connection = connection.clone();
    let (stop, mut stopped) = oneshot::channel();
    let id = {
        let app = handle.state::<App>();
        let mut now = app.mic.now();
        if now.incoming.is_some() {
            // One at a time. Dropping the stream tells the other side.
            return;
        }
        now.last += 1;
        now.note = None;
        now.incoming = Some(Incoming {
            id: now.last,
            peer,
            way: Way::Off,
            player: None,
            _stop: stop,
        });
        now.last
    };
    spawn(async move {
        let app = handle.state::<App>();
        loop {
            let piece = tokio::select! {
                piece = nexus_transport::mic::read(&mut stream) => piece,
                _ = &mut stopped => None,
                _ = connection.closed() => None,
            };
            let Some(piece) = piece else { break };
            let now = app.mic.now();
            let incoming = now.incoming.as_ref().filter(|now| now.id == id);
            if let Some(player) = incoming.and_then(|now| now.player.as_ref()) {
                player.add(&piece);
            }
        }
        app.mic.now().incoming.take_if(|now| now.id == id);
    });
}
