//! Diagnostic QUIC exchange between two ephemeral, mutually authenticated peers.
use nexus_core::Session;
use nexus_protocol::{checked_len, Envelope};
use quinn::{
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
    Endpoint, RecvStream, SendStream,
};
use rustls::{
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    server::WebPkiClientVerifier,
    RootCertStore,
};
use std::{
    io::Error,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ALPN: &[u8] = b"nexus-diagnostics/1";
const SAMPLES: usize = 100;
/// How many bytes may be on their way. More would let video pile up on a slow network, where
/// it arrives late, instead of leaving pictures out.
const UNSENT: u64 = 256 * 1024;

/// Begins fast enough for a whole picture of a screen. The usual start takes several round trips.
fn pace() -> Arc<quinn::congestion::CubicConfig> {
    let mut pace = quinn::congestion::CubicConfig::default();
    pace.initial_window(128 * 1024);
    Arc::new(pace)
}

pub mod control;
mod identity;
pub use identity::{find_identity, identity_fingerprint, init_identity};

struct Identity {
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    fn temporary() -> Result<Self> {
        let pair = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        Ok(Self {
            cert: pair.cert.into(),
            key: pair.key_pair.serialize_der().into(),
        })
    }
    fn roots(&self) -> Result<RootCertStore> {
        let mut roots = RootCertStore::empty();
        roots.add(self.cert.clone())?;
        Ok(roots)
    }
}

async fn server(identity: Identity, trusted: RootCertStore, bind: SocketAddr) -> Result<Endpoint> {
    let verifier = WebPkiClientVerifier::builder_with_provider(
        Arc::new(trusted),
        Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    )
    .build()?;
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_client_cert_verifier(verifier)
    .with_single_cert(vec![identity.cert], identity.key.into())?;
    tls.alpn_protocols = vec![ALPN.to_vec(), session::ALPN.to_vec()];
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    let mut limits = quinn::TransportConfig::default();
    limits
        // The heartbeat, one request to control this computer, and two of its displays.
        .max_concurrent_bidi_streams(4u8.into())
        .congestion_controller_factory(pace())
        .send_window(UNSENT)
        // Copied text, files in both directions, and the answers to them.
        .max_concurrent_uni_streams(8u8.into());
    config.transport_config(Arc::new(limits));
    // A listener that was just stopped can hold its port for a moment.
    for _ in 0..20 {
        match Endpoint::server(config.clone(), bind) {
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            result => return Ok(result?),
        }
    }
    Ok(Endpoint::server(config, bind)?)
}

fn client(
    identity: Identity,
    trusted: RootCertStore,
    bind: SocketAddr,
    alpn: &[u8],
) -> Result<Endpoint> {
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(trusted)
    .with_client_auth_cert(vec![identity.cert], identity.key.into())?;
    tls.alpn_protocols = vec![alpn.to_vec()];
    let mut endpoint = Endpoint::client(bind)?;
    let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    let mut limits = quinn::TransportConfig::default();
    // The same for the other direction, where the heartbeat is ours.
    limits
        .max_concurrent_bidi_streams(3u8.into())
        .congestion_controller_factory(pace())
        .send_window(UNSENT)
        .max_concurrent_uni_streams(8u8.into());
    config.transport_config(Arc::new(limits));
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

/// A wildcard local address of the same family as `remote`.
fn any_address(remote: SocketAddr) -> SocketAddr {
    if remote.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    }
}

async fn read(stream: &mut RecvStream) -> Result<Envelope> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).await?;
    let mut buf = vec![0; checked_len(header)?];
    stream.read_exact(&mut buf).await?;
    Ok(Envelope::parse(&buf)?)
}
async fn write(stream: &mut SendStream, msg: Envelope) -> Result<()> {
    stream.write_all(&msg.frame()?).await?;
    Ok(())
}

fn peer_certificate(connection: &quinn::Connection) -> Result<CertificateDer<'static>> {
    let identity = connection
        .peer_identity()
        .ok_or_else(|| Error::other("missing peer identity"))?;
    let chain = identity
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| Error::other("unexpected peer identity type"))?;
    let peer = chain
        .first()
        .ok_or_else(|| Error::other("empty peer certificate chain"))?;
    Ok(peer.clone())
}

fn check_peer_trust(connection: &quinn::Connection) -> Result<()> {
    trust::check(&peer_certificate(connection)?)
}

/// Whether the peer asked for a long-lived session rather than a diagnostic run.
fn wants_session(connection: &quinn::Connection) -> bool {
    connection
        .handshake_data()
        .and_then(|data| data.downcast::<quinn::crypto::rustls::HandshakeData>().ok())
        .is_some_and(|data| data.protocol.as_deref() == Some(session::ALPN))
}

async fn serve_connection(connection: quinn::Connection, persistent: bool) -> Result<()> {
    if persistent {
        check_peer_trust(&connection)?;
    }
    let (mut tx, mut rx) = connection.accept_bi().await?;
    let hello = read(&mut rx).await?;
    let mut session = Session::new(hello.session.as_slice().try_into()?);
    write(&mut tx, session.respond(&hello)?).await?;
    for _ in 0..SAMPLES {
        if persistent {
            check_peer_trust(&connection)?;
        }
        write(&mut tx, session.respond(&read(&mut rx).await?)?).await?;
    }
    tx.finish()?;
    tx.stopped().await?;
    Ok(())
}

#[derive(Debug)]
pub struct Report {
    pub samples: usize,
    pub p50: Duration,
    pub p95: Duration,
}

async fn exchange(local: &Endpoint, address: SocketAddr) -> Result<Report> {
    let connection = local.connect(address, "localhost")?.await?;
    let (mut tx, mut rx) = connection.open_bi().await?;
    let mut id = [0; 16];
    getrandom::fill(&mut id)?;
    let mut session = Session::new(id);
    write(&mut tx, session.request()).await?;
    session.confirm(&read(&mut rx).await?)?;
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        write(&mut tx, session.request()).await?;
        session.confirm(&read(&mut rx).await?)?;
        times.push(start.elapsed());
    }
    tx.finish()?;
    rx.read_to_end(0).await?;
    times.sort_unstable();
    Ok(Report {
        samples: times.len(),
        p50: times[49],
        p95: times[94],
    })
}

async fn run(local: Endpoint, remote: Endpoint) -> Result<Report> {
    let (_, report) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            async {
                let connection = remote
                    .accept()
                    .await
                    .ok_or_else(|| Error::other("listener closed"))?
                    .await?;
                serve_connection(connection, false).await
            },
            exchange(&local, remote.local_addr()?)
        )
    })
    .await??;
    Ok(report)
}

pub async fn loopback() -> Result<Report> {
    let a = Identity::temporary()?;
    let b = Identity::temporary()?;
    let trust_a = a.roots()?;
    let trust_b = b.roots()?;
    run(
        client(a, trust_b, ([127, 0, 0, 1], 0).into(), ALPN)?,
        server(b, trust_a, ([127, 0, 0, 1], 0).into()).await?,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn local_exchange() -> Result<()> {
        let report = loopback().await?;
        assert_eq!(report.samples, 100);
        assert!(report.p95 >= report.p50);
        Ok(())
    }
    #[tokio::test]
    async fn rejects_untrusted_certificates() -> Result<()> {
        for wrong_client in [true, false] {
            let a = Identity::temporary()?;
            let b = Identity::temporary()?;
            let other = Identity::temporary()?;
            let trust_a = if wrong_client { &other } else { &a }.roots()?;
            let trust_b = if wrong_client { &b } else { &other }.roots()?;
            let err = run(
                client(a, trust_b, ([127, 0, 0, 1], 0).into(), ALPN)?,
                server(b, trust_a, ([127, 0, 0, 1], 0).into()).await?,
            )
            .await
            .unwrap_err();
            assert!(
                matches!(
                    err.downcast_ref::<quinn::ConnectionError>(),
                    Some(
                        quinn::ConnectionError::TransportError(_)
                            | quinn::ConnectionError::ConnectionClosed(_)
                    )
                ),
                "{err:?}"
            );
        }
        Ok(())
    }
}

pub mod about;
pub mod browse;
pub mod camera;
pub mod clip;
pub mod discovery;

pub mod mic;
pub mod same;
pub mod transfer;
pub mod trust;

pub mod seek;
pub mod session;
pub mod speed;
pub mod wake;

/// Listen for diagnostic runs and long-lived sessions from certificates already imported by the user.
/// Calls `ready` with the bound port and runs until `stop` completes.
pub async fn listen_trusted(
    port: u16,
    sessions: session::Sessions,
    stop: impl std::future::Future<Output = ()>,
    ready: impl FnOnce(u16),
) -> Result<()> {
    let identity = identity::stored_identity()?;
    let mut roots = RootCertStore::empty();
    for peer in trust::list()? {
        roots.add(trust::get(&peer)?)?;
    }
    if roots.is_empty() {
        return Err(Error::other("no trusted peers; import a certificate first").into());
    }
    let endpoint = server(identity, roots, ([0, 0, 0, 0], port).into()).await?;
    ready(endpoint.local_addr()?.port());
    tokio::pin!(stop);
    loop {
        tokio::select! {
            incoming=endpoint.accept()=> {
                let Some(incoming)=incoming else {break};
                let sessions=sessions.clone();
                tokio::spawn(async move {
                    if let Ok(connection)=incoming.await {
                        if wants_session(&connection) {
                            let _=session::serve(connection,sessions).await;
                            return;
                        }
                        let _=tokio::time::timeout(Duration::from_secs(15),serve_connection(connection,true)).await;
                    }
                });
            },
            _=&mut stop=>break,
        }
    }
    endpoint.close(0u32.into(), b"stopped");
    endpoint.wait_idle().await;
    Ok(())
}

/// Ping a specifically trusted certificate at a manual address.
pub async fn ping_trusted(address: SocketAddr, fingerprint: &str) -> Result<Report> {
    let identity = identity::stored_identity()?;
    let mut roots = RootCertStore::empty();
    roots.add(trust::get(fingerprint)?)?;
    let endpoint = client(identity, roots, any_address(address), ALPN)?;
    let report =
        tokio::time::timeout(Duration::from_secs(15), exchange(&endpoint, address)).await??;
    endpoint.close(0u32.into(), b"complete");
    Ok(report)
}

pub mod pairing;
