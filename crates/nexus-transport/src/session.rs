//! Long-lived authenticated sessions with heartbeats and automatic reconnection.
//! Either side may ask for control over one, see `control`. Restoring a connection never
//! restores remote control.
use super::{
    any_address, client, identity::certificate_fingerprint, peer_certificate, read, trust, write,
    Identity, Result,
};
use nexus_core::Session;
use quinn::{Connection, ConnectionError, Endpoint, TransportErrorCode};
use rustls::{pki_types::CertificateDer, RootCertStore};
use std::{
    collections::HashMap,
    future::Future,
    io::Error,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};

pub(super) const ALPN: &[u8] = b"nexus-session/1";
const REVOKED: u32 = 1;
const REPLACED: u32 = 2;

#[derive(Clone, Copy)]
struct Pace {
    heartbeat: Duration,
    /// How long either side waits for the next message before giving up.
    silence: Duration,
    first_retry: Duration,
    longest_retry: Duration,
    /// A session this old counts as healthy, so the next failure retries quickly.
    stable: Duration,
}

const PACE: Pace = Pace {
    heartbeat: Duration::from_secs(1),
    silence: Duration::from_secs(5),
    first_retry: Duration::from_secs(1),
    longest_retry: Duration::from_secs(10),
    stable: Duration::from_secs(10),
};

type OnOpen = Arc<dyn Fn(String, Connection) + Send + Sync>;

/// Sessions opened by other devices. Each device has at most one; the newest wins.
#[derive(Clone, Default)]
pub struct Sessions {
    open: Arc<Mutex<HashMap<String, Connection>>>,
    on_open: Option<OnOpen>,
}

impl Sessions {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Connection>> {
        self.open.lock().unwrap_or_else(|error| error.into_inner())
    }
    /// The same sessions, running `on_open` with the fingerprint and connection of each new one.
    pub fn on_open(&self, on_open: impl Fn(String, Connection) + Send + Sync + 'static) -> Self {
        Self {
            open: self.open.clone(),
            on_open: Some(Arc::new(on_open)),
        }
    }
    pub fn connection(&self, peer: &str) -> Option<Connection> {
        self.lock().get(peer).cloned()
    }
    /// Fingerprints of the devices connected right now.
    pub fn peers(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }
    fn enter(&self, peer: &str, connection: &Connection) {
        if let Some(old) = self.lock().insert(peer.to_owned(), connection.clone()) {
            old.close(REPLACED.into(), b"replaced");
        }
    }
    fn leave(&self, peer: &str, connection: &Connection) {
        let mut sessions = self.lock();
        if sessions
            .get(peer)
            .is_some_and(|current| current.stable_id() == connection.stable_id())
        {
            sessions.remove(peer);
        }
    }
}

pub(super) async fn serve(connection: Connection, sessions: Sessions) -> Result<()> {
    serve_with(connection, sessions, PACE, |cert| {
        trust::check(cert).is_ok()
    })
    .await
}

async fn serve_with(
    connection: Connection,
    sessions: Sessions,
    pace: Pace,
    trusted: impl Fn(&CertificateDer<'static>) -> bool,
) -> Result<()> {
    let cert = peer_certificate(&connection)?;
    if !trusted(&cert) {
        connection.close(REVOKED.into(), b"not trusted");
        return Err(Error::other("peer is not trusted").into());
    }
    let peer = trust::canonical(&certificate_fingerprint(&cert))?;
    sessions.enter(&peer, &connection);
    let result: Result<()> = async {
        let (mut tx, mut rx) = timeout(pace.silence, connection.accept_bi()).await??;
        // Only now, because the first stream is always the heartbeat.
        if let Some(on_open) = &sessions.on_open {
            on_open(peer.clone(), connection.clone());
        }
        let mut session: Option<Session> = None;
        loop {
            let request = timeout(pace.silence, read(&mut rx)).await??;
            // Checked on every heartbeat, so revoking ends a session that is already open.
            if !trusted(&cert) {
                connection.close(REVOKED.into(), b"not trusted");
                return Err(Error::other("peer is not trusted").into());
            }
            let session = match &mut session {
                Some(session) => session,
                None => session.insert(Session::new(request.session.as_slice().try_into()?)),
            };
            write(&mut tx, session.respond(&request)?).await?;
        }
    }
    .await;
    sessions.leave(&peer, &connection);
    // Has no effect when a more specific reason was already given.
    connection.close(0u32.into(), b"ended");
    result
}

#[derive(Clone, Debug)]
pub enum LinkState {
    Connecting,
    /// Round trip of the latest heartbeat.
    Connected(Duration),
    Waiting {
        reason: String,
        retry: Duration,
    },
}

enum End {
    /// Worth trying again.
    Lost(String),
    /// Trying again cannot help until someone acts.
    Refused(String),
}

fn explain(error: &ConnectionError) -> End {
    let is_tls = |code: TransportErrorCode| (0x100..0x200).contains(&u64::from(code));
    match error {
        ConnectionError::ApplicationClosed(close) if close.error_code == REVOKED.into() => {
            End::Refused("the other computer no longer trusts this one".into())
        }
        ConnectionError::ApplicationClosed(close) if close.error_code == REPLACED.into() => {
            End::Refused("a newer session from this computer took over".into())
        }
        ConnectionError::ApplicationClosed(_) => {
            End::Lost("the other computer ended the session".into())
        }
        ConnectionError::ConnectionClosed(close) if is_tls(close.error_code) => End::Refused(
            "the other computer refused this one. It may not trust it, or may run another version"
                .into(),
        ),
        ConnectionError::TransportError(error) if is_tls(error.code) => {
            End::Lost("a different device answered at this address".into())
        }
        ConnectionError::TimedOut => End::Lost("the other computer did not answer".into()),
        other => End::Lost(other.to_string()),
    }
}

/// Where to try to reach a computer.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub address: SocketAddr,
    /// Found on the network, where anyone can answer. Nobody there can end the search for good.
    guess: bool,
}
impl Place {
    pub fn guess(address: SocketAddr) -> Self {
        Self {
            address,
            guess: true,
        }
    }
}
impl From<SocketAddr> for Place {
    fn from(address: SocketAddr) -> Self {
        Self {
            address,
            guess: false,
        }
    }
}

fn lost(error: impl std::fmt::Display) -> End {
    End::Lost(error.to_string())
}

struct Peer<T> {
    identity: Identity,
    roots: RootCertStore,
    trusted: T,
    /// Runs once for every connection that works.
    live: Box<dyn Fn(&Connection) + Send + Sync>,
    pace: Pace,
}

impl<T: Fn() -> bool> Peer<T> {
    /// One connection, from dialing until it ends.
    async fn attempt(
        &self,
        place: Result<Place>,
        slot: &mut Option<Endpoint>,
        since: &mut Option<Instant>,
        report: &mut impl FnMut(LinkState),
    ) -> End {
        let connection = match self.dial(place, slot).await {
            Ok(connection) => connection,
            Err(end) => return end,
        };
        let error = tokio::select! {
            result = self.beat(&connection, since, report) => match result {
                Ok(end) => return end,
                Err(error) => error,
            },
            // Notice a closed connection at once instead of at the next heartbeat.
            reason = connection.closed() => return explain(&reason),
        };
        match connection.close_reason() {
            Some(reason) => explain(&reason),
            None if error.is::<tokio::time::error::Elapsed>() => {
                End::Lost("the other computer stopped answering".into())
            }
            None => lost(error),
        }
    }

    async fn dial(
        &self,
        place: Result<Place>,
        slot: &mut Option<Endpoint>,
    ) -> std::result::Result<Connection, End> {
        let Place { address, guess } = place.map_err(lost)?;
        // A fresh socket per attempt also picks up changed network interfaces.
        let identity = Identity {
            cert: self.identity.cert.clone(),
            key: self.identity.key.clone_key(),
        };
        let endpoint = slot.insert(
            client(identity, self.roots.clone(), any_address(address), ALPN).map_err(lost)?,
        );
        let connecting = endpoint.connect(address, "localhost").map_err(lost)?;
        match timeout(self.pace.silence, connecting).await {
            Ok(result) => result.map_err(|error| match explain(&error) {
                End::Refused(reason) if guess => End::Lost(reason),
                end => end,
            }),
            Err(_) => Err(explain(&ConnectionError::TimedOut)),
        }
    }

    async fn beat(
        &self,
        connection: &Connection,
        since: &mut Option<Instant>,
        report: &mut impl FnMut(LinkState),
    ) -> Result<End> {
        let (mut tx, mut rx) = connection.open_bi().await?;
        let mut id = [0; 16];
        getrandom::fill(&mut id)?;
        let mut session = Session::new(id);
        loop {
            if !(self.trusted)() {
                connection.close(REVOKED.into(), b"not trusted");
                return Ok(End::Refused(NOT_TRUSTED.into()));
            }
            let start = Instant::now();
            write(&mut tx, session.request()).await?;
            session.confirm(&timeout(self.pace.silence, read(&mut rx)).await??)?;
            if since.is_none() {
                *since = Some(Instant::now());
                (self.live)(connection);
            }
            report(LinkState::Connected(start.elapsed()));
            sleep(self.pace.heartbeat).await;
        }
    }

    async fn supervise<R: Future<Output = Result<Place>>>(
        &self,
        mut resolve: impl FnMut() -> R,
        stop: impl Future<Output = ()>,
        mut report: impl FnMut(LinkState),
    ) -> Result<()> {
        tokio::pin!(stop);
        let mut failures = 0;
        loop {
            if !(self.trusted)() {
                return Err(Error::other(NOT_TRUSTED).into());
            }
            report(LinkState::Connecting);
            let mut endpoint = None;
            let mut since = None;
            let end = tokio::select! {
                _ = &mut stop => None,
                end = async {
                    let place = resolve().await;
                    self.attempt(place, &mut endpoint, &mut since, &mut report).await
                } => Some(end),
            };
            if let Some(endpoint) = endpoint {
                endpoint.close(0u32.into(), b"stopped");
                let _ = timeout(Duration::from_secs(1), endpoint.wait_idle()).await;
            }
            let reason = match end {
                None => return Ok(()),
                Some(End::Refused(reason)) => return Err(Error::other(reason).into()),
                Some(End::Lost(reason)) => reason,
            };
            if since.is_some_and(|since| since.elapsed() >= self.pace.stable) {
                failures = 0;
            }
            let retry = backoff(self.pace, failures);
            failures += 1;
            report(LinkState::Waiting { reason, retry });
            tokio::select! {
                _ = &mut stop => return Ok(()),
                _ = sleep(retry) => {}
            }
        }
    }
}

const NOT_TRUSTED: &str = "this computer no longer trusts the other one";

/// Doubles up to the limit, plus up to a quarter so devices do not retry in step.
fn backoff(pace: Pace, failures: u32) -> Duration {
    let base = pace
        .first_retry
        .saturating_mul(1 << failures.min(16))
        .min(pace.longest_retry);
    let mut random = [0u8; 1];
    let _ = getrandom::fill(&mut random);
    base + base.mul_f64(f64::from(random[0]) / 1024.)
}

/// Stay connected to a trusted device until `stop` completes. `resolve` runs before every
/// attempt so a changed address is picked up. `live` gets each connection that works. Returns
/// an error only when retrying is pointless, such as after trust was removed on either side.
pub async fn stay_connected<R: Future<Output = Result<Place>>>(
    fingerprint: &str,
    resolve: impl FnMut() -> R,
    stop: impl Future<Output = ()>,
    live: impl Fn(&Connection) + Send + Sync + 'static,
    report: impl FnMut(LinkState),
) -> Result<()> {
    let mut roots = RootCertStore::empty();
    roots.add(trust::get(fingerprint)?)?;
    let peer = Peer {
        identity: super::identity::stored_identity()?,
        roots,
        trusted: || trust::get(fingerprint).is_ok(),
        live: Box::new(live),
        pace: PACE,
    };
    peer.supervise(resolve, stop, report).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::{mpsc, oneshot};

    const FAST: Pace = Pace {
        heartbeat: Duration::from_millis(20),
        silence: Duration::from_millis(400),
        first_retry: Duration::from_millis(20),
        longest_retry: Duration::from_millis(100),
        stable: Duration::from_secs(10),
    };

    fn copy(identity: &Identity) -> Identity {
        Identity {
            cert: identity.cert.clone(),
            key: identity.key.clone_key(),
        }
    }

    struct Host {
        endpoint: Endpoint,
        sessions: Sessions,
        trusted: Arc<AtomicBool>,
    }
    async fn host(identity: &Identity, guest: &Identity, port: u16) -> Result<Host> {
        host_with(identity, guest, port, Sessions::default()).await
    }
    async fn host_with(
        identity: &Identity,
        guest: &Identity,
        port: u16,
        sessions: Sessions,
    ) -> Result<Host> {
        let bind = ([127, 0, 0, 1], port).into();
        let host = Host {
            endpoint: crate::server(copy(identity), guest.roots()?, bind).await?,
            sessions,
            trusted: Arc::new(AtomicBool::new(true)),
        };
        let (endpoint, sessions, trusted) = (
            host.endpoint.clone(),
            host.sessions.clone(),
            host.trusted.clone(),
        );
        tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let (sessions, trusted) = (sessions.clone(), trusted.clone());
                tokio::spawn(async move {
                    let connection = incoming.await?;
                    serve_with(connection, sessions, FAST, |_| {
                        trusted.load(Ordering::SeqCst)
                    })
                    .await
                });
            }
        });
        Ok(host)
    }

    struct Guest {
        states: mpsc::UnboundedReceiver<LinkState>,
        stop: oneshot::Sender<()>,
        trusted: Arc<AtomicBool>,
        connections: mpsc::UnboundedReceiver<Connection>,
        task: tokio::task::JoinHandle<Result<()>>,
    }
    fn guest(identity: &Identity, host: &Identity, address: SocketAddr) -> Result<Guest> {
        let (send, states) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let trusted = Arc::new(AtomicBool::new(true));
        let flag = trusted.clone();
        let (opened, connections) = mpsc::unbounded_channel();
        let (identity, roots) = (copy(identity), host.roots()?);
        let task = tokio::spawn(async move {
            let peer = Peer {
                identity,
                roots,
                trusted: move || flag.load(Ordering::SeqCst),
                live: Box::new(move |connection| {
                    let _ = opened.send(connection.clone());
                }),
                pace: FAST,
            };
            let stopped = async {
                let _ = stopped.await;
            };
            let report = |state| {
                let _ = send.send(state);
            };
            peer.supervise(|| async move { Ok(address.into()) }, stopped, report)
                .await
        });
        Ok(Guest {
            states,
            stop,
            trusted,
            connections,
            task,
        })
    }
    impl Guest {
        async fn until(&mut self, wanted: impl Fn(&LinkState) -> bool) -> Result<()> {
            timeout(Duration::from_secs(5), async {
                while let Some(state) = self.states.recv().await {
                    if wanted(&state) {
                        return Ok(());
                    }
                }
                Err(Error::other("supervisor ended early").into())
            })
            .await?
        }
        async fn refusal(self) -> Result<String> {
            let result = timeout(Duration::from_secs(5), self.task).await??;
            Ok(result.expect_err("must stop with a reason").to_string())
        }
    }
    fn connected(state: &LinkState) -> bool {
        matches!(state, LinkState::Connected(_))
    }
    async fn eventually(check: impl Fn() -> bool) -> Result<()> {
        timeout(Duration::from_secs(5), async {
            while !check() {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        Ok(())
    }

    #[tokio::test]
    async fn reconnects_after_the_other_side_restarts_then_stops_cleanly() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let first = host(&a, &b, 0).await?;
        let address = first.endpoint.local_addr()?;
        let mut guest = guest(&b, &a, address)?;
        guest.until(connected).await?;
        assert_eq!(first.sessions.peers().len(), 1);

        first.endpoint.close(0u32.into(), b"stopped");
        guest
            .until(|state| matches!(state, LinkState::Waiting { .. }))
            .await?;
        eventually(|| first.sessions.peers().is_empty()).await?;
        first.endpoint.wait_idle().await;
        drop(first);

        let second = host(&a, &b, address.port()).await?;
        guest.until(connected).await?;
        assert_eq!(second.sessions.peers().len(), 1);
        guest.stop.send(()).unwrap();
        timeout(Duration::from_secs(5), guest.task).await???;
        eventually(|| second.sessions.peers().is_empty()).await
    }

    #[tokio::test]
    async fn revoking_on_either_side_ends_the_session_for_good() -> Result<()> {
        for on_host in [true, false] {
            let (a, b) = (Identity::temporary()?, Identity::temporary()?);
            let host = host(&a, &b, 0).await?;
            let mut guest = guest(&b, &a, host.endpoint.local_addr()?)?;
            guest.until(connected).await?;
            let flag = if on_host {
                &host.trusted
            } else {
                &guest.trusted
            };
            flag.store(false, Ordering::SeqCst);
            let reason = guest.refusal().await?;
            assert!(reason.contains("no longer trusts"), "{reason}");
            eventually(|| host.sessions.peers().is_empty()).await?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_newer_session_replaces_the_old_one() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let host = host(&a, &b, 0).await?;
        let address = host.endpoint.local_addr()?;
        let mut old = guest(&b, &a, address)?;
        old.until(connected).await?;
        let mut new = guest(&b, &a, address)?;
        new.until(connected).await?;
        assert!(old.refusal().await?.contains("took over"));
        new.until(connected).await?;
        assert_eq!(host.sessions.peers().len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn either_side_can_ask_for_control_while_the_heartbeat_goes_on() -> Result<()> {
        use crate::control::{drive, host as serve_control, Owner, Way};
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (opened, mut incoming) = mpsc::unbounded_channel();
        let sessions = Sessions::default().on_open(move |peer, connection| {
            let _ = opened.send((peer, connection));
        });
        let host = host_with(&a, &b, 0, sessions).await?;
        let mut guest = guest(&b, &a, host.endpoint.local_addr()?)?;
        guest.until(connected).await?;
        let near = guest.connections.recv().await.unwrap();
        let (peer, far) = incoming.recv().await.unwrap();
        assert!(host.sessions.connection(&peer).is_some());
        for (from, to) in [(&near, &far), (&far, &near), (&near, &far)] {
            let (_events, inbox) = mpsc::channel(1);
            let owner = Owner::default();
            let forever = std::future::pending::<String>();
            let deny = || Err::<Nobody, _>("asked and answered".to_owned());
            let served = serve_control(
                to,
                &owner,
                async |_| crate::control::Leave::Control,
                || true,
                crate::control::Meanwhile {
                    stop: forever,
                    asks: || {},
                    leave: tokio::sync::watch::channel(Default::default()).1,
                },
                deny,
                || Err("no screen".into()),
            );
            let (asked, served) = tokio::join!(
                drive(from, Way::Beside(nexus_control::Side::Right), inbox, |_| {}),
                served
            );
            assert!(served.is_err());
            assert!(asked
                .unwrap_err()
                .to_string()
                .contains("asked and answered"));
        }
        guest.until(connected).await?;
        assert!(near.close_reason().is_none());
        Ok(())
    }

    struct Nobody;
    impl nexus_control::Injector for Nobody {
        fn motion(&mut self, _: f64, _: f64) -> std::result::Result<(), String> {
            Ok(())
        }
        fn key(&mut self, _: u32, _: nexus_control::Press) -> std::result::Result<(), String> {
            Ok(())
        }
        fn letter(&mut self, _: char) -> std::result::Result<(), String> {
            Ok(())
        }
        fn button(&mut self, _: nexus_control::Button, _: bool) -> std::result::Result<(), String> {
            Ok(())
        }
        fn wheel(&mut self, _: f64, _: f64) -> std::result::Result<(), String> {
            Ok(())
        }
        fn edge(&mut self, _: nexus_control::Side) -> Option<f64> {
            None
        }
        fn enter(&mut self, _: nexus_control::Side, _: f64) -> std::result::Result<(), String> {
            Ok(())
        }
        fn point(&mut self, _: u8, _: f64, _: f64) -> std::result::Result<(), String> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn an_unknown_device_is_refused_without_retrying() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let host = host(&a, &Identity::temporary()?, 0).await?;
        let guest = guest(&b, &a, host.endpoint.local_addr()?)?;
        assert!(guest.refusal().await?.contains("refused"));
        assert!(host.sessions.peers().is_empty());
        Ok(())
    }

    #[test]
    fn retries_slow_down_to_the_limit() {
        for (failures, seconds) in [(0, 1), (1, 2), (3, 8), (4, 10), (u32::MAX, 10)] {
            let delay = backoff(PACE, failures).as_secs_f64();
            let base = f64::from(seconds);
            assert!((base..=base * 1.25).contains(&delay), "{failures}: {delay}");
        }
    }
}
