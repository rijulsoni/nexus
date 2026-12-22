//! Pairing over QUIC with mutual TLS 1.3. Each side accepts only the certificate whose
//! fingerprint its user entered, so approvals travel on a connection to that exact device.
use super::{
    any_address,
    identity::{certificate_fingerprint, stored_identity},
    trust, Identity, Result,
};
use quinn::{
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
    Connection, ConnectionError, Endpoint, Incoming, RecvStream, SendStream, TransportConfig,
};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
    CertificateError, DigitallySignedStruct, DistinguishedName, SignatureScheme,
};
use std::{
    future::Future,
    io::{Error, ErrorKind},
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{task::JoinSet, time::timeout};

const ALPN: &[u8] = b"nexus-pairing/1";
const GREETING: &[u8; 8] = b"NXPAIR2!";
const WAIT: Duration = Duration::from_secs(120);
const APPROVAL: Duration = Duration::from_secs(110);
const STEP: Duration = Duration::from_secs(10);
const MAX_PENDING: usize = 16;

/// Accepts one certificate, identified by its full SHA-256 fingerprint. The TLS signature
/// check still runs, so holding a copy of the public certificate is not enough.
#[derive(Debug)]
struct Pinned {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    fn check(&self, cert: &CertificateDer<'_>) -> std::result::Result<(), rustls::Error> {
        if trust::canonical(&certificate_fingerprint(cert))
            .ok()
            .as_ref()
            == Some(&self.fingerprint)
        {
            Ok(())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }
}

macro_rules! signature_checks {
    () => {
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            let algorithms = &self.provider.signature_verification_algorithms;
            verify_tls12_signature(message, cert, signature, algorithms)
        }
        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            let algorithms = &self.provider.signature_verification_algorithms;
            verify_tls13_signature(message, cert, signature, algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.provider
                .signature_verification_algorithms
                .supported_schemes()
        }
    };
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        self.check(cert).map(|()| ServerCertVerified::assertion())
    }
    signature_checks!();
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        cert: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        self.check(cert).map(|()| ClientCertVerified::assertion())
    }
    signature_checks!();
}

fn pinned(expected: &str) -> Result<Arc<Pinned>> {
    Ok(Arc::new(Pinned {
        fingerprint: trust::canonical(expected)?,
        provider: Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    }))
}

/// Keep the connection alive while people read the prompt.
fn transport() -> Arc<TransportConfig> {
    let mut config = TransportConfig::default();
    config
        .keep_alive_interval(Some(Duration::from_secs(5)))
        .max_concurrent_bidi_streams(1u8.into())
        .max_concurrent_uni_streams(0u8.into());
    Arc::new(config)
}

fn server(identity: Identity, expected: &str, bind: SocketAddr) -> Result<Endpoint> {
    let verifier = pinned(expected)?;
    let mut tls = rustls::ServerConfig::builder_with_provider(verifier.provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.cert], identity.key.into())?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    config.transport_config(transport());
    Ok(Endpoint::server(config, bind)?)
}

fn client(mut tls: rustls::ClientConfig, bind: SocketAddr) -> Result<Endpoint> {
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    config.transport_config(transport());
    let mut endpoint = Endpoint::client(bind)?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

fn client_tls(identity: Identity, expected: &str) -> Result<rustls::ClientConfig> {
    let verifier = pinned(expected)?;
    Ok(
        rustls::ClientConfig::builder_with_provider(verifier.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(vec![identity.cert], identity.key.into())?,
    )
}

fn denied(message: &str) -> Box<dyn std::error::Error + Send + Sync> {
    Error::new(ErrorKind::PermissionDenied, message).into()
}

struct Link {
    connection: Connection,
    tx: SendStream,
    rx: RecvStream,
}

async fn read_greeting(rx: &mut RecvStream) -> Result<()> {
    let mut greeting = [0u8; 8];
    rx.read_exact(&mut greeting).await?;
    if &greeting != GREETING {
        return Err(Error::new(ErrorKind::InvalidData, "unsupported pairing protocol").into());
    }
    Ok(())
}

async fn greet_client(incoming: Incoming) -> Result<Link> {
    let connection = incoming.await?;
    let (mut tx, mut rx) = connection.accept_bi().await?;
    read_greeting(&mut rx).await?;
    tx.write_all(GREETING).await?;
    Ok(Link { connection, tx, rx })
}

/// The reply proves that the other side verified this device too. In TLS 1.3 the client's
/// handshake completes before the server has checked the client certificate.
async fn greet_server(endpoint: &Endpoint, address: SocketAddr) -> Result<Link> {
    let connection = endpoint.connect(address, "localhost")?.await?;
    let (mut tx, mut rx) = connection.open_bi().await?;
    tx.write_all(GREETING).await?;
    if let Err(error) = read_greeting(&mut rx).await {
        return Err(match connection.close_reason() {
            Some(reason) => reason.into(),
            None => error,
        });
    }
    Ok(Link { connection, tx, rx })
}

/// Other devices on the network cannot use up the attempt: failed handshakes are ignored.
async fn accept(endpoint: &Endpoint, wait: Duration) -> Result<Link> {
    let deadline = tokio::time::sleep(wait);
    tokio::pin!(deadline);
    let mut pending = JoinSet::new();
    let mut rejected = false;
    loop {
        tokio::select! {
            incoming = endpoint.accept(), if pending.len() < MAX_PENDING => {
                let incoming = incoming.ok_or_else(|| Error::other("listener closed"))?;
                pending.spawn(timeout(STEP, greet_client(incoming)));
            }
            Some(finished) = pending.join_next() => match finished {
                Ok(Ok(Ok(link))) => return Ok(link),
                _ => rejected = true,
            },
            _ = &mut deadline => return Err(denied(if rejected {
                "a device tried to pair, but the fingerprints did not match on both sides"
            } else {
                "no device connected in time"
            })),
        }
    }
}

async fn reach(endpoint: &Endpoint, address: SocketAddr) -> Result<Link> {
    let result = timeout(STEP, greet_server(endpoint, address))
        .await
        .map_err(|_| Error::new(ErrorKind::TimedOut, "the other device did not answer"))?;
    result.map_err(|error| match error.downcast_ref::<ConnectionError>() {
        Some(ConnectionError::TransportError(_)) => {
            denied("the other device has a different fingerprint from the one entered here")
        }
        Some(ConnectionError::ConnectionClosed(_)) => {
            denied("the other device is expecting a different fingerprint")
        }
        _ => error,
    })
}

async fn agree<F: Future<Output = bool>>(
    link: Link,
    approve: impl FnOnce(String) -> F,
    save: impl FnOnce(&[u8], &str) -> Result<String>,
) -> Result<String> {
    let Link {
        connection,
        mut tx,
        mut rx,
    } = link;
    let chain = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok())
        .ok_or_else(|| Error::other("missing peer identity"))?;
    let peer_cert = chain
        .first()
        .ok_or_else(|| Error::other("empty peer certificate chain"))?;
    let actual = certificate_fingerprint(peer_cert);

    // Ask locally while watching the peer, so a refusal there ends the prompt here.
    let local = async {
        let approved = timeout(APPROVAL, approve(actual.clone()))
            .await
            .unwrap_or(false);
        tx.write_all(&[u8::from(approved)]).await?;
        if approved {
            return Ok(());
        }
        // Deliver the refusal before the connection goes away.
        let _ = tx.finish();
        let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
        Err(denied("pairing was not approved on this device"))
    };
    let peer = async {
        let mut answer = [0u8; 1];
        match timeout(APPROVAL + STEP, rx.read_exact(&mut answer)).await {
            Ok(Ok(())) if answer == [1] => Ok(()),
            _ => Err(denied("the other device did not approve pairing")),
        }
    };
    tokio::try_join!(local, peer)?;

    let was_trusted = trust::get(&actual).is_ok();
    let saved = save(peer_cert, &actual)?;
    let confirmation: Result<()> = async {
        tx.write_all(&[1]).await?;
        tx.finish()?;
        let mut answer = [0u8; 1];
        match timeout(STEP, rx.read_exact(&mut answer)).await {
            Ok(Ok(())) if answer == [1] => Ok(()),
            _ => Err(Error::new(
                ErrorKind::ConnectionAborted,
                "the other device did not save trust",
            )
            .into()),
        }
    }
    .await;
    if confirmation.is_err() && !was_trusted {
        let _ = trust::revoke(&actual);
    }
    confirmation?;
    // Closing discards undelivered data, so wait until the peer has our confirmation.
    let _ = timeout(STEP, tx.stopped()).await;
    Ok(saved)
}

async fn close(endpoint: Endpoint) {
    endpoint.close(0u32.into(), b"");
    let _ = timeout(Duration::from_secs(2), endpoint.wait_idle()).await;
}

pub async fn listen<F: Future<Output = bool>>(
    port: u16,
    expected: &str,
    approve: impl FnOnce(String) -> F,
) -> Result<String> {
    let bind = (Ipv4Addr::UNSPECIFIED, port).into();
    let endpoint = server(stored_identity()?, expected, bind)?;
    println!(
        "Pairing on UDP {}. Waiting for the other device.",
        endpoint.local_addr()?.port()
    );
    let result = match accept(&endpoint, WAIT).await {
        Ok(link) => agree(link, approve, trust::add_certificate).await,
        Err(error) => Err(error),
    };
    close(endpoint).await;
    result
}

pub async fn connect<F: Future<Output = bool>>(
    address: SocketAddr,
    expected: &str,
    approve: impl FnOnce(String) -> F,
) -> Result<String> {
    let tls = client_tls(stored_identity()?, expected)?;
    let endpoint = client(tls, any_address(address))?;
    let result = match reach(&endpoint, address).await {
        Ok(link) => agree(link, approve, trust::add_certificate).await,
        Err(error) => Err(error),
    };
    close(endpoint).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const LOCAL: ([u8; 4], u16) = ([127, 0, 0, 1], 0);

    fn copy(identity: &Identity) -> Identity {
        Identity {
            cert: identity.cert.clone(),
            key: identity.key.clone_key(),
        }
    }
    fn fingerprint(identity: &Identity) -> String {
        certificate_fingerprint(&identity.cert)
    }
    async fn linked(a: &Identity, b: &Identity) -> Result<(Endpoint, Endpoint, Link, Link)> {
        let listener = server(copy(a), &fingerprint(b), LOCAL.into())?;
        let caller = client(client_tls(copy(b), &fingerprint(a))?, LOCAL.into())?;
        let address = listener.local_addr()?;
        let (left, right) = tokio::try_join!(accept(&listener, STEP), reach(&caller, address))?;
        Ok((listener, caller, left, right))
    }

    #[tokio::test]
    async fn saves_only_when_both_approve() -> Result<()> {
        for (first, second) in [(true, true), (false, true), (true, false)] {
            let (a, b) = (Identity::temporary()?, Identity::temporary()?);
            let (_listener, _caller, left, right) = linked(&a, &b).await?;
            let saves = AtomicUsize::new(0);
            let save = |_: &[u8], fp: &str| {
                saves.fetch_add(1, Ordering::SeqCst);
                Ok(fp.to_owned())
            };
            let (x, y) = tokio::join!(
                agree(left, |_| async move { first }, save),
                agree(right, |_| async move { second }, save),
            );
            if first && second {
                assert_eq!((x?, y?), (fingerprint(&b), fingerprint(&a)));
                assert_eq!(saves.load(Ordering::SeqCst), 2);
            } else {
                assert!(x.is_err() && y.is_err());
                assert_eq!(saves.load(Ordering::SeqCst), 0);
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn refusal_ends_an_unanswered_prompt() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (_listener, _caller, left, right) = linked(&a, &b).await?;
        let never_save = |_: &[u8], _: &str| -> Result<String> { panic!("must not save") };
        let (waiting, refusing) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                agree(left, |_| std::future::pending(), never_save),
                agree(right, |_| async { false }, never_save),
            )
        })
        .await?;
        assert!(waiting.is_err() && refusing.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn strangers_are_rejected_without_using_up_the_attempt() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let stranger = Identity::temporary()?;
        let listener = server(copy(&a), &fingerprint(&b), LOCAL.into())?;
        let address = listener.local_addr()?;
        let attempts = async {
            // Not the device the listener expects.
            let tls = client_tls(copy(&stranger), &fingerprint(&a))?;
            let caller = client(tls, LOCAL.into())?;
            let error = reach(&caller, address).await.err().unwrap().to_string();
            assert!(error.contains("expecting a different"), "{error}");
            // The listener is not the device this caller expects.
            let tls = client_tls(copy(&b), &fingerprint(&stranger))?;
            let caller = client(tls, LOCAL.into())?;
            let error = reach(&caller, address).await.err().unwrap().to_string();
            assert!(error.contains("has a different"), "{error}");
            let caller = client(client_tls(copy(&b), &fingerprint(&a))?, LOCAL.into())?;
            let link = reach(&caller, address).await?;
            Ok((caller, link))
        };
        let (_link, _right) = tokio::try_join!(accept(&listener, STEP), attempts)?;
        Ok(())
    }

    #[tokio::test]
    async fn copied_certificate_without_its_key_is_rejected() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let attacker = Identity::temporary()?;
        let listener = server(copy(&a), &fingerprint(&b), LOCAL.into())?;
        let verifier = pinned(&fingerprint(&a))?;
        let key = verifier
            .provider
            .key_provider
            .load_private_key(attacker.key.into())?;
        let forged = rustls::sign::CertifiedKey::new(vec![b.cert], key);
        let tls = rustls::ClientConfig::builder_with_provider(verifier.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_cert_resolver(Arc::new(rustls::sign::SingleCertAndKey::from(forged)));
        let caller = client(tls, LOCAL.into())?;
        let address = listener.local_addr()?;
        let (accepted, reached) = tokio::join!(
            accept(&listener, Duration::from_secs(1)),
            reach(&caller, address)
        );
        assert!(accepted.is_err() && reached.is_err());
        Ok(())
    }
}
