#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Dashboard commands. The WebView sends intent; validation and trust stay in Rust.
mod camera;
mod clip;
mod control;
mod copies;
mod files;
mod history;
mod later;
mod mic;
mod overlay;
mod prefs;
mod record;
mod same;
mod talk;
mod tray;
mod typing;
mod versions;

use nexus_core::config::{self, Config};
use nexus_platform::startup;
use nexus_transport::{
    control::{Connection, Owner},
    discovery, pairing, seek,
    session::{stay_connected, LinkState, Sessions},
    trust,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{Arc, Mutex},
};
use tauri::{async_runtime::JoinHandle, AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{oneshot, Mutex as AsyncMutex};

const SESSION_PORT: u16 = 49048;
const PAIR_PORT: u16 = 49049;

type Reply<T> = Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

struct Service {
    port: u16,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Reply<()>>,
}

#[derive(Default)]
struct App {
    visible: AsyncMutex<Option<Service>>,
    session: AsyncMutex<Option<Service>>,
    /// Sessions other devices opened to this one.
    incoming: Sessions,
    /// Sessions this device keeps open, by fingerprint.
    links: Mutex<HashMap<String, Link>>,
    phone: AsyncMutex<Option<nexus_phone::Remote>>,
    control: Mutex<control::Control>,
    camera: camera::Camera,
    mic: mic::Mic,
    clip: clip::Clip,
    files: files::Files,
    versions: versions::Versions,
    history: history::Notes,
    record: record::Record,
    chosen: prefs::Chosen,
    talk: talk::Talk,
    folders: same::Folders,
    copies: copies::Copies,
    later: later::Later,
    /// While another computer may come without being asked about.
    #[cfg(any(target_os = "macos", windows))]
    awake: Mutex<Option<nexus_platform::Awake>>,
    /// What the user calls the other computers, by fingerprint. Only for showing.
    names: Mutex<HashMap<String, String>>,
    /// Lets one computer at a time control this one.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    owner: Owner,
    /// Held for the length of a pairing attempt, so only one can run.
    pairing: AsyncMutex<()>,
    cancel: Mutex<Option<oneshot::Sender<()>>>,
    answer: Mutex<Option<oneshot::Sender<bool>>>,
}

impl App {
    /// The open connection to a device, whichever side started it.
    fn connection(&self, peer: &str) -> Option<Connection> {
        let ours = self.links.lock().unwrap().get(peer).and_then(|link| {
            let connection = link.connection.lock().unwrap().clone();
            connection.filter(|connection| connection.close_reason().is_none())
        });
        ours.or_else(|| self.incoming.connection(peer))
    }
}

/// What a new connection can be used for, whichever side opened it.
fn opened(handle: &AppHandle, peer: String, connection: Connection) {
    history::met(handle, &peer, &connection);
    clip::welcome(handle, peer.clone(), connection.clone());
    control::welcome(handle, peer, connection);
}

struct Link {
    /// The address from the user.
    entered: String,
    state: Arc<Mutex<LinkView>>,
    /// The latest one that worked. It may have closed since.
    connection: Arc<Mutex<Option<Connection>>>,
    /// Dropping this ends the session.
    _stop: oneshot::Sender<()>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum LinkView {
    Connecting,
    /// `rtt` is in milliseconds, and absent when the other device opened the session.
    Connected {
        rtt: Option<f64>,
        /// "older" or "newer" when control cannot work, "silent" when it is older but may.
        version: Option<&'static str>,
        system: Option<&'static str>,
        moved: Option<Moved>,
        /// Its network cards, with which it can be woken later.
        cards: Vec<String>,
        /// Absent if it has none, or has not said.
        battery: Option<versions::Charge>,
    },
    Waiting {
        reason: String,
        retry: f64,
    },
    Ended {
        reason: String,
    },
}

/// The router gave the other computer a new address, and it was found there.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Moved {
    from: String,
    to: IpAddr,
}

/// Only a plain address of a home or office network goes stale. A name, or the address in a
/// private network such as Tailscale, stays as the user entered it.
fn moved(entered: &str, reached: SocketAddr) -> Option<Moved> {
    let old: Ipv4Addr = entered.trim().parse().ok()?;
    let new = match reached.ip() {
        IpAddr::V4(new) if new.is_private() => new,
        _ => return None,
    };
    (old.is_private() && old != new && reached.port() == SESSION_PORT).then(|| Moved {
        from: entered.to_owned(),
        to: new.into(),
    })
}

impl From<LinkState> for LinkView {
    fn from(state: LinkState) -> Self {
        match state {
            LinkState::Connecting => Self::Connecting,
            LinkState::Connected(rtt) => Self::Connected {
                rtt: Some(rtt.as_secs_f64() * 1000.),
                version: None,
                system: None,
                moved: None,
                cards: Vec::new(),
                battery: None,
            },
            LinkState::Waiting { reason, retry } => Self::Waiting {
                reason,
                retry: retry.as_secs_f64(),
            },
        }
    }
}

/// Wait until a new service reports its port, or return why it could not start.
async fn started(
    ready: oneshot::Receiver<u16>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Reply<()>>,
) -> Reply<Service> {
    match ready.await {
        Ok(port) => Ok(Service { port, stop, task }),
        Err(_) => Err(match task.await {
            Ok(Err(error)) => error,
            _ => "the service stopped before it was ready".into(),
        }),
    }
}

async fn stop(service: Option<Service>) {
    if let Some(service) = service {
        let _ = service.stop.send(());
        let _ = service.task.await;
    }
}

fn port_of(slot: &mut Option<Service>) -> Option<u16> {
    if slot
        .as_ref()
        .is_some_and(|service| service.task.inner().is_finished())
    {
        *slot = None;
    }
    slot.as_ref().map(|service| service.port)
}

fn device_name() -> String {
    config::default_path()
        .and_then(|path| config::load(&path))
        .map(|config| config.display_name)
        .unwrap_or_else(|_| {
            let host = gethostname::gethostname().to_string_lossy().into_owned();
            let short = host.split('.').next().unwrap_or_default().to_owned();
            Config::new(short).map_or_else(|_| "This computer".into(), |c| c.display_name)
        })
}

/// The address of the default route. Connecting a UDP socket sends no packets.
fn local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip())
}

async fn resolve(address: String, default_port: u16) -> Reply<SocketAddr> {
    let address = address.trim().to_owned();
    if address.is_empty() {
        return Err("enter an address".into());
    }
    if let Ok(ip) = address.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, default_port));
    }
    let full = if address.contains(':') {
        address
    } else {
        format!("{address}:{default_port}")
    };
    tauri::async_runtime::spawn_blocking(move || discovery::resolve(&full))
        .await
        .map_err(text)?
        .map_err(text)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    name: String,
    platform: String,
    ip: Option<IpAddr>,
    visible: bool,
    session_port: Option<u16>,
    version: &'static str,
    permissions: [(&'static str, String); 3],
}

#[tauri::command]
async fn status(app: State<'_, App>) -> Reply<Status> {
    let p = nexus_platform::preflight();
    Ok(Status {
        name: device_name(),
        platform: format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
        ip: local_ip(),
        visible: port_of(&mut *app.visible.lock().await).is_some(),
        session_port: port_of(&mut *app.session.lock().await),
        version: env!("CARGO_PKG_VERSION"),
        permissions: [
            ("Input monitoring", p.listen.to_string()),
            ("Input posting", p.post.to_string()),
            ("Screen capture", p.screen.to_string()),
        ],
    })
}

/// Off the async threads: the credential store can wait on a system prompt.
#[tauri::command]
async fn identity(create: bool) -> Reply<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        if create {
            nexus_transport::init_identity().map(Some)
        } else {
            nexus_transport::find_identity()
        }
        .map_err(text)
    })
    .await
    .map_err(text)?
}

#[tauri::command]
async fn set_name(name: String) -> Reply<()> {
    let config = Config::new(name.trim().to_owned())
        .map_err(|_| "Use 1 to 64 characters for the name.".to_owned())?;
    let path = config::default_path().map_err(text)?;
    config::save(&path, &config).map_err(text)
}

/// Whether the system opens NEXUS when the user logs in.
#[tauri::command]
async fn opens_itself() -> bool {
    startup::is_on()
}

#[tauri::command]
async fn set_opens_itself(on: bool) -> Reply<()> {
    startup::set(on).map_err(text)
}

#[tauri::command]
async fn peers() -> Reply<Vec<String>> {
    trust::list().map_err(text)
}

#[tauri::command]
async fn revoke(app: State<'_, App>, fingerprint: String) -> Reply<()> {
    trust::revoke(&fingerprint).map_err(text)?;
    app.links.lock().unwrap().remove(&fingerprint);
    stay_awake(&app).await;
    Ok(())
}

/// Open a session and keep it open, reconnecting as needed. Replaces an existing one.
#[tauri::command]
fn connect(handle: AppHandle, app: State<'_, App>, address: String, fingerprint: String) {
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let state = Arc::new(Mutex::new(LinkView::Connecting));
    let link = Link {
        entered: address.clone(),
        state: state.clone(),
        connection: Arc::default(),
        _stop: stop_tx,
    };
    let current = link.connection.clone();
    app.links.lock().unwrap().insert(fingerprint.clone(), link);
    let peer = fingerprint.clone();
    let seeker = seek::Seeker::default();
    let seen = seeker.clone();
    let live = move |connection: &Connection| {
        seen.reached(connection.remote_address());
        *current.lock().unwrap() = Some(connection.clone());
        opened(&handle, peer.clone(), connection.clone());
    };
    tauri::async_runtime::spawn(async move {
        let find = || {
            let (address, seeker) = (address.clone(), seeker.clone());
            async move {
                let entered = async { resolve(address, SESSION_PORT).await.map_err(Into::into) };
                seeker.next(entered, seek::search()).await
            }
        };
        let stopped = async {
            let _ = stop_rx.await;
        };
        let report = |next: LinkState| *state.lock().unwrap() = next.into();
        if let Err(error) = stay_connected(&fingerprint, find, stopped, live, report).await {
            let reason = text(error);
            *state.lock().unwrap() = LinkView::Ended { reason };
        }
    });
}

#[tauri::command]
fn disconnect(app: State<'_, App>, fingerprint: String) {
    app.links.lock().unwrap().remove(&fingerprint);
}

#[tauri::command]
fn links(app: State<'_, App>) -> HashMap<String, LinkView> {
    let mut views: HashMap<_, _> = app
        .links
        .lock()
        .unwrap()
        .iter()
        .map(|(peer, link)| {
            let mut view = link.state.lock().unwrap().clone();
            if let LinkView::Connected { moved: new, .. } = &mut view {
                let connection = link.connection.lock().unwrap();
                *new = connection
                    .as_ref()
                    .and_then(|connection| moved(&link.entered, connection.remote_address()));
            }
            (peer.clone(), view)
        })
        .collect();
    for peer in app.incoming.peers() {
        views.entry(peer).or_insert(LinkView::Connected {
            rtt: None,
            version: None,
            system: None,
            moved: None,
            cards: Vec::new(),
            battery: None,
        });
    }
    for (peer, view) in &mut views {
        if let LinkView::Connected {
            version,
            system,
            cards,
            battery,
            ..
        } = view
        {
            if let Some(connection) = app.connection(peer) {
                (*version, *system) = app.versions.of(&connection);
                *cards = app.versions.cards(&connection);
                *battery = app.versions.battery(&connection);
            }
        }
    }
    views
}

#[tauri::command]
async fn set_visible(app: State<'_, App>, on: bool) -> Reply<()> {
    advertise(&app, on).await
}

async fn advertise(app: &App, on: bool) -> Reply<()> {
    let mut slot = app.visible.lock().await;
    stop(slot.take()).await;
    if on {
        let (stop_tx, stop_rx) = oneshot::channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = tauri::async_runtime::spawn(async move {
            let stopped = async {
                let _ = stop_rx.await;
            };
            discovery::listen(&device_name(), stopped, |port| {
                let _ = ready_tx.send(port);
            })
            .await
            .map_err(text)
        });
        *slot = Some(started(ready_rx, stop_tx, task).await?);
    }
    Ok(())
}

#[tauri::command]
async fn set_listening(handle: AppHandle, app: State<'_, App>, on: bool) -> Reply<()> {
    let mut slot = app.session.lock().await;
    stop(slot.take()).await;
    if on {
        let incoming = app
            .incoming
            .on_open(move |peer, connection| opened(&handle, peer, connection));
        let (stop_tx, stop_rx) = oneshot::channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = tauri::async_runtime::spawn(async move {
            let stopped = async {
                let _ = stop_rx.await;
            };
            // Without it everything still works, as long as the address stays the same.
            let mut beacon = None;
            nexus_transport::listen_trusted(SESSION_PORT, incoming, stopped, |port| {
                beacon = seek::Beacon::start(port).ok();
                let _ = ready_tx.send(port);
            })
            .await
            .map_err(text)
        });
        *slot = Some(started(ready_rx, stop_tx, task).await?);
    }
    drop(slot);
    stay_awake(&app).await;
    Ok(())
}

fn expects_someone() -> bool {
    trust::list().is_ok_and(|peers| peers.iter().any(|peer| trust::unattended(peer)))
}

/// A computer that sleeps or locks itself cannot be used from elsewhere. So it stays awake while
/// it accepts connections and another one may come without being asked about.
async fn stay_awake(app: &App) {
    let wanted = port_of(&mut *app.session.lock().await).is_some() && expects_someone();
    #[cfg(any(target_os = "macos", windows))]
    {
        let mut awake = app.awake.lock().unwrap();
        if !wanted {
            *awake = None;
        } else if awake.is_none() {
            *awake = nexus_platform::Awake::start();
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = wanted;
}

#[derive(Serialize)]
struct Nearby {
    name: String,
    address: IpAddr,
}

/// One entry per advertised name, preferring IPv4. Names are untrusted text.
fn nearby(found: Vec<(String, SocketAddr)>, own: Option<(String, u16)>) -> Vec<Nearby> {
    let mut devices = BTreeMap::<String, IpAddr>::new();
    for (full, address) in found {
        let name: String = full
            .trim_end_matches("._nexus._udp.local.")
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        if own
            .as_ref()
            .is_some_and(|(n, port)| *n == name && *port == address.port())
        {
            continue;
        }
        let best = devices.entry(name).or_insert(address.ip());
        if address.is_ipv4() && !best.is_ipv4() {
            *best = address.ip();
        }
    }
    devices
        .into_iter()
        .map(|(name, address)| Nearby { name, address })
        .collect()
}

#[tauri::command]
async fn discover(app: State<'_, App>) -> Reply<Vec<Nearby>> {
    let found = discovery::discover().await.map_err(text)?;
    // Only now, because pairing may have made this computer visible in the meantime.
    let own = port_of(&mut *app.visible.lock().await).map(|port| (device_name(), port));
    Ok(nearby(found, own))
}

#[derive(Serialize)]
struct Timing {
    samples: usize,
    p50: f64,
    p95: f64,
}

impl From<nexus_transport::Report> for Timing {
    fn from(report: nexus_transport::Report) -> Self {
        Self {
            samples: report.samples,
            p50: report.p50.as_secs_f64() * 1000.,
            p95: report.p95.as_secs_f64() * 1000.,
        }
    }
}

#[tauri::command]
async fn ping(address: String, fingerprint: String) -> Reply<Timing> {
    let address = resolve(address, SESSION_PORT).await?;
    let report = nexus_transport::ping_trusted(address, &fingerprint).await;
    report.map(Timing::from).map_err(text)
}

#[tauri::command]
async fn loopback() -> Reply<Timing> {
    let report = nexus_transport::loopback().await;
    report.map(Timing::from).map_err(text)
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PhoneView {
    Off,
    NeedsPermission {
        limited: bool,
        /// This macOS calls the setting System & App Protection Override.
        split: bool,
    },
    On {
        link: String,
        phone: Option<String>,
        /// It is looking at the screen.
        watching: bool,
        /// The name of the last file it sent.
        received: Option<String>,
        /// The file on its way to the phone.
        sending: Option<SendingView>,
        /// How the last file to the phone ended.
        sent: Option<SentView>,
    },
}

#[derive(Serialize)]
struct SendingView {
    name: String,
    percent: u8,
    waiting: usize,
}

#[derive(Serialize)]
struct SentView {
    name: String,
    error: Option<String>,
}

fn phone_view(remote: &Option<nexus_phone::Remote>) -> PhoneView {
    match remote {
        None => PhoneView::Off,
        Some(remote) => PhoneView::On {
            link: remote.link().to_owned(),
            phone: remote.phone(),
            watching: remote.watching(),
            received: remote
                .received()
                .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned())),
            sending: remote.sending().map(|file| SendingView {
                percent: (file.done.saturating_mul(100) / file.size.max(1)).min(100) as u8,
                name: file.name,
                waiting: file.waiting,
            }),
            sent: remote.sent().map(|file| SentView {
                name: file.name,
                error: file.error,
            }),
        },
    }
}

/// macOS 27.3 moved control of other apps out of the Accessibility setting.
fn split_permission() -> bool {
    static SPLIT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SPLIT.get_or_init(|| {
        let output = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output();
        output.is_ok_and(|output| is_split(&String::from_utf8_lossy(&output.stdout)))
    })
}

fn is_split(version: &str) -> bool {
    let mut parts = version
        .trim()
        .split('.')
        .map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (27u32, 3u32)
}

/// Open the macOS settings page where the user allows phone control.
#[tauri::command]
async fn open_control_settings() -> Reply<()> {
    open_privacy(if split_permission() {
        "Privacy_AccessibilityApps"
    } else {
        "Privacy_Accessibility"
    })
}

/// Give the frame of the window the colours that were chosen for the page, or those of the system.
#[tauri::command]
async fn theme_set(window: tauri::WebviewWindow, theme: Option<tauri::Theme>) -> Reply<()> {
    window.set_theme(theme).map_err(text)
}

/// Let the screen of another computer fill this one.
#[tauri::command]
async fn full_screen(window: tauri::WebviewWindow, on: bool) -> Reply<()> {
    window.set_fullscreen(on).map_err(text)
}

/// Open the macOS settings page where the user lets NEXUS show the screen.
#[tauri::command]
async fn open_screen_settings() -> Reply<()> {
    open_privacy("Privacy_ScreenCapture")
}

/// Whether this PC has the driver that an extra display needs. Absent where none is needed.
#[tauri::command]
async fn display_driver() -> Option<bool> {
    #[cfg(windows)]
    return Some(nexus_platform::can_add_display());
    #[cfg(not(windows))]
    None
}

/// Opens the page of the driver in the browser. The user decides there, and NEXUS installs nothing.
#[tauri::command]
async fn open_display_driver() -> Reply<()> {
    #[cfg(windows)]
    std::process::Command::new("explorer")
        .arg("https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/latest")
        .spawn()
        .map_err(text)?;
    Ok(())
}

fn open_privacy(page: &str) -> Reply<()> {
    let url =
        format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?{page}");
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .map_err(text)?;
    if status.success() {
        Ok(())
    } else {
        Err("Open System Settings, then Privacy & Security.".into())
    }
}

/// macOS may apply a new permission only to a fresh process.
#[tauri::command]
async fn reopen(app: AppHandle) {
    app.restart();
}

/// Locks, sleeps or restarts for another device, once the answer to it had time to leave.
fn power(what: nexus_phone::Power) -> Reply<()> {
    use nexus_phone::Power::{Lock, Restart, Sleep};
    use nexus_platform::power;
    #[cfg(target_os = "macos")]
    if what == Lock
        && !matches!(
            nexus_platform::preflight().post,
            nexus_platform::Access::Granted
        )
    {
        return Err("macOS does not let NEXUS press keys there".into());
    }
    if what == Restart {
        power::may_restart()?;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        let done = match what {
            Lock => power::lock(),
            Sleep => power::sleep(),
            Restart => power::restart(),
        };
        if let Err(reason) = done {
            eprintln!("{what:?}: {reason}");
        }
    });
    Ok(())
}

/// A display, for the phone. The main one until it wants another.
fn phone_sees() -> Reply<nexus_phone::View> {
    #[cfg(target_os = "macos")]
    if !nexus_platform::may_see_screen(true) {
        return Err("On the Mac, allow NEXUS under Privacy & Security, Screen & System Audio Recording. Then quit NEXUS there and open it again.".into());
    }
    let (give, pictures) = tokio::sync::mpsc::channel(1);
    // Half a second at most. On a slow network the rest is left out.
    let (play, sounds) = tokio::sync::mpsc::channel(25);
    let share = nexus_platform::ScreenShare::start(
        move |frame| {
            let picture = frame.map(|frame| nexus_phone::Picture {
                whole: frame.key,
                data: frame.data,
            });
            give.blocking_send(picture).is_ok()
        },
        move |sound| drop(play.try_send(sound)),
    );
    // Showing ends once both of these are gone.
    let share = Arc::new(share);
    let same = share.clone();
    Ok(nexus_phone::View {
        pictures,
        sounds,
        displays: nexus_platform::display_count().min(16) as u8,
        resize: Box::new(move |width, height, display| share.resize((width, height, display))),
        quality: Box::new(move |part| same.quality(part)),
    })
}

/// Let one phone control this computer. Always off until the user asks for it.
#[tauri::command]
async fn phone_start(handle: AppHandle, app: State<'_, App>, prompt: bool) -> Reply<PhoneView> {
    let mut slot = app.phone.lock().await;
    *slot = None;
    let control = match nexus_phone::system_control(prompt, nexus_platform::point_on) {
        Ok(control) => control,
        Err(nexus_phone::ControlError::Permission { limited }) => {
            let split = split_permission();
            return Ok(PhoneView::NeedsPermission { limited, split });
        }
        Err(error) => return Err(text(error)),
    };
    let address = local_ip().ok_or("Connect this computer to a network first.")?;
    let computer = nexus_phone::Computer {
        locked: nexus_platform::screen_locked,
        show: Box::new(phone_sees),
        power,
        look: {
            let handle = handle.clone();
            Arc::new(move |folder| files::for_phone(&handle, folder))
        },
        find: {
            let handle = handle.clone();
            Arc::new(move |folder, words, stopped| {
                files::found_for_phone(&handle, folder, words, stopped)
            })
        },
        tell: {
            let handle = handle.clone();
            Box::new(move |name, did| history::phone(&handle, name, did))
        },
    };
    let port = nexus_phone::PORT;
    let folder = handle.path().download_dir().map_err(text)?;
    let name = device_name();
    let remote = nexus_phone::start(&name, address, port, control, &folder, computer).await;
    *slot = Some(remote.map_err(text)?);
    Ok(phone_view(&slot))
}

#[tauri::command]
async fn phone_stop(app: State<'_, App>) -> Reply<()> {
    *app.phone.lock().await = None;
    Ok(())
}

/// Ask which files to send to the phone. The paths never reach the WebView.
#[tauri::command]
async fn send_to_phone(window: tauri::WebviewWindow, app: State<'_, App>) -> Reply<()> {
    let (done, chosen) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Send to phone")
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
    let slot = app.phone.lock().await;
    if slot.as_ref().is_some_and(|remote| remote.send_files(paths)) {
        Ok(())
    } else {
        Err("The phone is not connected any more.".into())
    }
}

#[tauri::command]
async fn stop_sending(app: State<'_, App>) -> Reply<()> {
    if let Some(remote) = app.phone.lock().await.as_ref() {
        remote.stop_sending();
    }
    Ok(())
}

#[tauri::command]
fn set_names(app: State<'_, App>, names: HashMap<String, String>) {
    *app.names.lock().unwrap() = names;
}

fn show(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Lets go of every key and button that another device holds here, before the program ends.
fn let_go(handle: &AppHandle) {
    let app = handle.state::<App>();
    let hosted = app.control.lock().unwrap().in_use().0.is_some();
    control::control_stop(handle.state());
    control::control_leave(handle.state());
    let phone = app.phone.try_lock().ok().and_then(|mut slot| slot.take());
    if hosted || phone.is_some() {
        drop(phone);
        // Both are ended by other threads, which stop with the program.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    history::end(handle);
    #[cfg(windows)]
    nexus_platform::remove_display();
}

/// Files dropped on the window go to the computer whose screen it shows, or else to the phone while
/// one is connected, or else to the computer. Closing the window keeps NEXUS in the menu bar.
fn on_window(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == control::SECOND {
        // Really closes, and takes no files.
        if matches!(event, tauri::WindowEvent::Destroyed) {
            control::second_closed(window.app_handle());
        }
        return;
    }
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        if tray::is_there(window.app_handle()) && window.hide().is_ok() {
            api.prevent_close();
        }
    }
    let tauri::WindowEvent::DragDrop(event) = event else {
        return;
    };
    let paths = match event {
        tauri::DragDropEvent::Drop { paths, .. } => paths,
        tauri::DragDropEvent::Enter { .. } => return files::dragged(window.app_handle(), true),
        tauri::DragDropEvent::Leave => return files::dragged(window.app_handle(), false),
        _ => return,
    };
    if files::dropped(window.app_handle(), paths) {
        return;
    }
    let (handle, paths) = (window.app_handle().clone(), paths.clone());
    tauri::async_runtime::spawn(async move {
        let app = handle.state::<App>();
        let to_phone = |remote: &nexus_phone::Remote| remote.send_files(paths.clone());
        // The phone takes only files.
        let folder = paths.iter().any(|path| path.is_dir());
        if !folder && app.phone.lock().await.as_ref().is_some_and(to_phone) {
            return;
        }
        // Only when it is clear which computer is meant.
        let mut connected = trust::list().unwrap_or_default();
        connected.retain(|peer| app.connection(peer).is_some());
        if let [peer] = connected.as_slice() {
            let _ = files::send(&handle, peer.clone(), paths);
        }
    });
}

/// Show the last file from the phone in its folder, without opening it.
#[tauri::command]
async fn show_received(app: State<'_, App>) -> Reply<()> {
    let slot = app.phone.lock().await;
    let path = slot.as_ref().and_then(|remote| remote.received());
    show_file(&path.ok_or("No file has arrived yet.")?)
}

fn show_file(path: &std::path::Path) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let started = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(target_os = "windows")]
    let started = std::process::Command::new("explorer")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let started = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    started.map(drop).map_err(text)
}

#[tauri::command]
async fn phone_status(app: State<'_, App>) -> Reply<PhoneView> {
    Ok(phone_view(&*app.phone.lock().await))
}

/// What the user compares on both screens.
#[derive(Clone, Serialize)]
struct Question {
    code: String,
    name: String,
}

#[derive(Serialize)]
struct PairedView {
    fingerprint: String,
    name: String,
    address: IpAddr,
}

/// Pair with the device at `address`, or wait for one that comes here. While waiting, this
/// computer can be found nearby.
#[tauri::command]
async fn pair(
    handle: AppHandle,
    app: State<'_, App>,
    address: Option<String>,
) -> Reply<PairedView> {
    let _only = app
        .pairing
        .try_lock()
        .map_err(|_| "Another pairing is already running.".to_owned())?;
    let (cancel_tx, cancel_rx) = oneshot::channel();
    *app.cancel.lock().unwrap() = Some(cancel_tx);
    // Being found is only a help. The address works without it.
    let shown = address.is_none()
        && port_of(&mut *app.visible.lock().await).is_none()
        && advertise(&app, true).await.is_ok();
    // The device in question, if it was not trusted before.
    let fresh = Mutex::new(None);
    let approve = |offer: pairing::Offer| {
        if trust::get(&offer.fingerprint).is_err() {
            *fresh.lock().unwrap() = Some(offer.fingerprint);
        }
        let (answer_tx, answer_rx) = oneshot::channel();
        *app.answer.lock().unwrap() = Some(answer_tx);
        let question = Question {
            code: offer.code,
            name: offer.name,
        };
        let asked = handle.emit("pair-approval", question).is_ok();
        async move { asked && answer_rx.await.unwrap_or(false) }
    };
    let name = device_name();
    let attempt = async {
        match address {
            Some(address) => {
                let address = resolve(address, PAIR_PORT).await?;
                pairing::connect(address, &name, approve)
                    .await
                    .map_err(text)
            }
            None => pairing::listen(PAIR_PORT, &name, approve)
                .await
                .map_err(text),
        }
    };
    let result = tokio::select! {
        result = attempt => result,
        _ = cancel_rx => {
            // Cancelling between the save and the peer's confirmation must not leave trust.
            if let Some(fingerprint) = fresh.lock().unwrap().take() {
                let _ = trust::revoke(&fingerprint);
            }
            Err("Pairing cancelled.".into())
        }
    };
    app.answer.lock().unwrap().take();
    app.cancel.lock().unwrap().take();
    if shown {
        let _ = advertise(&app, false).await;
    }
    result.map(|paired| PairedView {
        fingerprint: paired.fingerprint,
        name: paired.name,
        address: paired.address,
    })
}

#[tauri::command]
fn answer_pair(app: State<'_, App>, approve: bool) {
    if let Some(answer) = app.answer.lock().unwrap().take() {
        let _ = answer.send(approve);
    }
}

#[tauri::command]
fn cancel_pair(app: State<'_, App>) {
    if let Some(cancel) = app.cancel.lock().unwrap().take() {
        let _ = cancel.send(());
    }
}

/// NEXUS that Windows started as administrator, or the uninstaller, does only this one thing and
/// ends.
#[cfg(windows)]
fn set_up_webcam() {
    use nexus_platform::webcam;
    let result = match std::env::args().nth(1).as_deref() {
        Some(webcam::INSTALL) => webcam::install(),
        Some(webcam::REMOVE) => webcam::remove(),
        Some(webcam::FORGET) => webcam::forget(),
        _ => return,
    };
    std::process::exit(result.is_err().into());
}

fn main() {
    #[cfg(windows)]
    set_up_webcam();
    tauri::Builder::default()
        // Otherwise the window registers for raw keyboard input while it is in front, and then
        // Windows keeps every key from the hook that sends them to the other computer.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .on_window_event(on_window)
        .setup(|app| {
            // Without it NEXUS still works, and closing the window ends it as before.
            if let Err(error) = tray::start(app.handle()) {
                eprintln!("no menu bar icon: {error}");
            }
            if let Err(error) = overlay::start(app.handle()) {
                eprintln!("no island: {error}");
            }
            files::clean(app.handle());
            prefs::start(app.handle());
            same::start(app.handle());
            // Nobody may be here to turn it on after a restart.
            if expects_someone() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let app = handle.state::<App>();
                    if let Err(error) = set_listening(handle.clone(), app, true).await {
                        eprintln!("cannot accept connections: {error}");
                    }
                });
            }
            // Opened by the system, NEXUS waits in the menu bar.
            let quiet = std::env::args().any(|word| word == startup::BACKGROUND);
            if !quiet || !tray::is_there(app.handle()) {
                show(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status,
            identity,
            set_name,
            peers,
            revoke,
            set_visible,
            set_listening,
            discover,
            ping,
            loopback,
            connect,
            disconnect,
            links,
            set_names,
            camera::camera_status,
            camera::camera_list,
            camera::camera_start,
            camera::camera_stop,
            camera::camera_next,
            camera::camera_decline,
            camera::camera_webcam,
            camera::camera_obs_page,
            mic::mic_status,
            mic::mic_list,
            mic::mic_start,
            versions::wake,
            history::history,
            history::history_clear,
            prefs::prefs,
            prefs::prefs_set,
            talk::talk_send,
            talk::talk_news,
            talk::talk_all,
            talk::talk_open,
            same::same_status,
            same::same_choose,
            same::same_stop,
            same::same_answer,
            same::same_show,
            mic::mic_stop,
            mic::mic_use,
            mic::mic_decline,
            mic::mic_cable_page,
            clip::clip_status,
            clip::clip_set,
            clip::open_paste_settings,
            control::control_status,
            control::control_start,
            control::control_leave,
            control::control_answer,
            control::control_change,
            control::control_wish,
            theme_set,
            control::control_stop,
            control::unattended,
            control::unattended_set,
            control::screen_start,
            control::screen_open,
            control::screen_more,
            control::screen_input,
            control::screen_next,
            control::screen_room,
            files::files_status,
            files::files_send,
            files::files_put,
            files::files_aim,
            files::files_look,
            files::files_peek,
            files::files_folder,
            files::files_rename,
            files::files_trash,
            files::speed_test,
            files::files_search,
            files::files_get,
            files::power_ask,
            files::health,
            files::programs,
            files::program_close,
            later::later_status,
            later::later_set,
            later::later_cancel,
            copies::copies,
            copies::copies_use,
            copies::copies_clear,
            typing::screen_type,
            typing::screen_type_stop,
            files::screen_hide,
            files::files_answer,
            files::files_stop,
            files::files_show,
            record::screenshot_save,
            record::recording_start,
            record::recording_add,
            record::recording_end,
            record::record_show,
            opens_itself,
            set_opens_itself,
            display_driver,
            open_display_driver,
            overlay::overlay_fit,
            full_screen,
            open_screen_settings,
            open_control_settings,
            reopen,
            phone_start,
            phone_stop,
            phone_status,
            show_received,
            send_to_phone,
            stop_sending,
            pair,
            answer_pair,
            cancel_pair
        ])
        .build(tauri::generate_context!())
        .expect("could not start NEXUS")
        .run(|handle, event| match event {
            tauri::RunEvent::Exit => let_go(handle),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show(handle),
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_permission_starts_with_27_3() {
        for (version, split) in [
            ("27.3\n", true),
            ("28.0", true),
            ("27.2.1", false),
            ("", false),
        ] {
            assert_eq!(is_split(version), split, "{version}");
        }
    }

    #[test]
    fn nearby_merges_addresses_and_hides_this_device() {
        let entry = |name: &str, address: &str| {
            (
                format!("{name}._nexus._udp.local."),
                address.parse().unwrap(),
            )
        };
        let found = vec![
            entry("Mine", "192.168.1.2:5000"),
            entry("Studio\u{1b}[31m", "[fd00::1]:6000"),
            entry("Studio\u{1b}[31m", "192.168.1.9:6000"),
        ];
        let devices = nearby(found, Some(("Mine".into(), 5000)));
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Studio[31m");
        assert_eq!(devices[0].address.to_string(), "192.168.1.9");
    }

    #[test]
    fn only_a_plain_local_address_is_replaced() {
        let reached = |ip: &str| SocketAddr::new(ip.parse().unwrap(), SESSION_PORT);
        let new = moved(" 192.168.1.5", reached("192.168.1.9")).unwrap();
        assert_eq!(
            (new.from.as_str(), new.to.to_string()),
            (" 192.168.1.5", "192.168.1.9".into())
        );
        for (entered, ip) in [
            ("192.168.1.5", "192.168.1.5"),
            ("100.80.1.1", "192.168.1.9"),
            ("home-laptop", "192.168.1.9"),
            ("192.168.1.5:5000", "192.168.1.9"),
            ("192.168.1.5", "100.80.1.1"),
        ] {
            assert_eq!(moved(entered, reached(ip)), None, "{entered} {ip}");
        }
    }

    #[test]
    fn addresses_use_the_default_port_unless_given() {
        tauri::async_runtime::block_on(async {
            for (input, expected) in [
                (" 10.0.0.5 ", "10.0.0.5:49048"),
                ("10.0.0.5:7000", "10.0.0.5:7000"),
                ("fd00::1", "[fd00::1]:49048"),
            ] {
                let actual = resolve(input.into(), SESSION_PORT).await.unwrap();
                assert_eq!(actual.to_string(), expected);
            }
            assert!(resolve("  ".into(), SESSION_PORT).await.is_err());
        });
    }
}
