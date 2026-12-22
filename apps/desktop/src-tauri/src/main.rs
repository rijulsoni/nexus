#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Dashboard commands. The WebView sends intent; validation and trust stay in Rust.
use nexus_core::config::{self, Config};
use nexus_transport::{discovery, pairing, trust};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::Mutex,
};
use tauri::{async_runtime::JoinHandle, AppHandle, Emitter, State};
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
    /// Held for the length of a pairing attempt, so only one can run.
    pairing: AsyncMutex<()>,
    cancel: Mutex<Option<oneshot::Sender<()>>>,
    answer: Mutex<Option<oneshot::Sender<bool>>>,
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

#[tauri::command]
async fn peers() -> Reply<Vec<String>> {
    trust::list().map_err(text)
}

#[tauri::command]
async fn revoke(fingerprint: String) -> Reply<()> {
    trust::revoke(&fingerprint).map_err(text)
}

#[tauri::command]
async fn set_visible(app: State<'_, App>, on: bool) -> Reply<()> {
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
async fn set_listening(app: State<'_, App>, on: bool) -> Reply<()> {
    let mut slot = app.session.lock().await;
    stop(slot.take()).await;
    if on {
        let (stop_tx, stop_rx) = oneshot::channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = tauri::async_runtime::spawn(async move {
            let stopped = async {
                let _ = stop_rx.await;
            };
            nexus_transport::listen_trusted(SESSION_PORT, stopped, |port| {
                let _ = ready_tx.send(port);
            })
            .await
            .map_err(text)
        });
        *slot = Some(started(ready_rx, stop_tx, task).await?);
    }
    Ok(())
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
    let own = port_of(&mut *app.visible.lock().await).map(|port| (device_name(), port));
    Ok(nearby(discovery::discover().await.map_err(text)?, own))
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

/// Pair with the device whose fingerprint the user entered. Waits for the other
/// device when `address` is absent.
#[tauri::command]
async fn pair(
    handle: AppHandle,
    app: State<'_, App>,
    address: Option<String>,
    fingerprint: String,
) -> Reply<String> {
    let _only = app
        .pairing
        .try_lock()
        .map_err(|_| "Another pairing is already running.".to_owned())?;
    let (cancel_tx, cancel_rx) = oneshot::channel();
    *app.cancel.lock().unwrap() = Some(cancel_tx);
    let was_trusted = trust::get(&fingerprint).is_ok();
    let approve = |actual: String| {
        let (answer_tx, answer_rx) = oneshot::channel();
        *app.answer.lock().unwrap() = Some(answer_tx);
        let asked = handle.emit("pair-approval", actual).is_ok();
        async move { asked && answer_rx.await.unwrap_or(false) }
    };
    let attempt = async {
        match address {
            Some(address) => {
                let address = resolve(address, PAIR_PORT).await?;
                pairing::connect(address, &fingerprint, approve)
                    .await
                    .map_err(text)
            }
            None => pairing::listen(PAIR_PORT, &fingerprint, approve)
                .await
                .map_err(text),
        }
    };
    let result = tokio::select! {
        result = attempt => result,
        _ = cancel_rx => {
            // Cancelling between the save and the peer's confirmation must not leave trust.
            if !was_trusted {
                let _ = trust::revoke(&fingerprint);
            }
            Err("Pairing cancelled.".into())
        }
    };
    app.answer.lock().unwrap().take();
    app.cancel.lock().unwrap().take();
    result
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

fn main() {
    tauri::Builder::default()
        .manage(App::default())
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
            pair,
            answer_pair,
            cancel_pair
        ])
        .run(tauri::generate_context!())
        .expect("could not start NEXUS");
}

#[cfg(test)]
mod tests {
    use super::*;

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
