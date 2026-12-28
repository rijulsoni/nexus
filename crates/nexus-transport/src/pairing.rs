//! Pairing over QUIC with mutual TLS 1.3. The two computers do not know each other yet, so
//! both show a short number made from both certificates and both random values. Only the same
//! number on both screens means that nobody sits in between. The caller commits to its random
//! value before it sees the other one, so somebody in between has one guess in a million and
//! cannot try numbers out.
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
    DigitallySignedStruct, DistinguishedName, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    io::{Error, ErrorKind},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{task::JoinSet, time::timeout};

const ALPN: &[u8] = b"nexus-pairing/2";
const GREETING: &[u8; 8] = b"NXPAIR3!";
const WAIT: Duration = Duration::from_secs(600);
const APPROVAL: Duration = Duration::from_secs(110);
const STEP: Duration = Duration::from_secs(10);
const MAX_PENDING: usize = 16;
const MAX_NAME: usize = 64;

/// What the user decides about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Six digits, the same on both screens unless somebody sits in between.
    pub code: String,
    /// What the other computer calls itself. Untrusted.
    pub name: String,
    pub fingerprint: String,
}

/// A computer that is trusted now.
#[derive(Clone, Debug)]
pub struct Paired {
    pub fingerprint: String,
    pub name: String,
    pub address: IpAddr,
}

/// Accepts any certificate, because the user decides afterwards. The TLS signature check still
/// runs, so whoever shows a certificate also holds its key.
#[derive(Debug)]
struct Unknown {
    provider: Arc<CryptoProvider>,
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

impl ServerCertVerifier for Unknown {
    fn verify_server_cert(
        &self,
        _cert: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    signature_checks!();
}

impl ClientCertVerifier for Unknown {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        _cert: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    signature_checks!();
}

fn unknown() -> Arc<Unknown> {
    Arc::new(Unknown {
        provider: Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    })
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

fn server(identity: Identity, bind: SocketAddr) -> Result<Endpoint> {
    let verifier = unknown();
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

fn client_tls(identity: Identity) -> Result<rustls::ClientConfig> {
    let verifier = unknown();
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
    offer: Offer,
    /// The other computer's certificate.
    cert: Vec<u8>,
}

fn random() -> Result<[u8; 32]> {
    let mut value = [0u8; 32];
    getrandom::fill(&mut value).map_err(Error::other)?;
    Ok(value)
}

fn commitment(random: &[u8; 32]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"nexus pairing commitment")
        .chain_update(random)
        .finalize()
        .into()
}

/// The caller always comes first, so both sides get the same number.
fn code(caller: (&[u8], &[u8; 32]), listener: (&[u8], &[u8; 32])) -> String {
    let digest: [u8; 32] = Sha256::new()
        .chain_update(b"nexus pairing number")
        .chain_update(Sha256::digest(caller.0))
        .chain_update(Sha256::digest(listener.0))
        .chain_update(caller.1)
        .chain_update(listener.1)
        .finalize()
        .into();
    let (first, _) = digest.split_first_chunk::<8>().expect("32 bytes");
    format!("{:06}", u64::from_be_bytes(*first) % 1_000_000)
}

/// The greeting, 32 bytes and the name of this computer.
async fn send_hello(tx: &mut SendStream, value: &[u8; 32], name: &str) -> Result<()> {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let mut hello = Vec::with_capacity(41 + end);
    hello.extend_from_slice(GREETING);
    hello.extend_from_slice(value);
    hello.push(end as u8);
    hello.extend_from_slice(&name.as_bytes()[..end]);
    tx.write_all(&hello).await?;
    Ok(())
}

async fn read_hello(rx: &mut RecvStream) -> Result<([u8; 32], String)> {
    let mut greeting = [0u8; 8];
    rx.read_exact(&mut greeting).await?;
    if &greeting != GREETING {
        return Err(Error::new(ErrorKind::InvalidData, "unsupported pairing protocol").into());
    }
    let mut value = [0u8; 32];
    rx.read_exact(&mut value).await?;
    let mut length = [0u8; 1];
    rx.read_exact(&mut length).await?;
    if usize::from(length[0]) > MAX_NAME {
        return Err(Error::new(ErrorKind::InvalidData, "the name is too long").into());
    }
    let mut name = vec![0u8; length[0].into()];
    rx.read_exact(&mut name).await?;
    Ok((value, plain(&String::from_utf8_lossy(&name))))
}

/// Without characters that could make the question on the screen read differently.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn certificate(connection: &Connection, own: &[u8]) -> Result<Vec<u8>> {
    let chain = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok())
        .ok_or_else(|| Error::other("missing peer identity"))?;
    let cert = chain
        .first()
        .ok_or_else(|| Error::other("empty peer certificate chain"))?;
    if cert.as_ref() == own {
        return Err(denied("this is the same computer"));
    }
    Ok(cert.to_vec())
}

async fn greet_client(incoming: Incoming, own: Arc<[u8]>, name: Arc<str>) -> Result<Link> {
    let connection = incoming.await?;
    let cert = certificate(&connection, &own)?;
    let (mut tx, mut rx) = connection.accept_bi().await?;
    let (promised, theirs) = read_hello(&mut rx).await?;
    let mine = random()?;
    send_hello(&mut tx, &mine, &name).await?;
    let mut revealed = [0u8; 32];
    rx.read_exact(&mut revealed).await?;
    if commitment(&revealed) != promised {
        return Err(denied("the other device changed its mind"));
    }
    let offer = Offer {
        code: code((&cert, &revealed), (&own, &mine)),
        name: theirs,
        fingerprint: certificate_fingerprint(&cert),
    };
    Ok(Link {
        connection,
        tx,
        rx,
        offer,
        cert,
    })
}

async fn greet_server(
    endpoint: &Endpoint,
    address: SocketAddr,
    own: &[u8],
    name: &str,
) -> Result<Link> {
    let connection = endpoint.connect(address, "localhost")?.await?;
    let cert = certificate(&connection, own)?;
    let greeted = async {
        let (mut tx, mut rx) = connection.open_bi().await?;
        let mine = random()?;
        send_hello(&mut tx, &commitment(&mine), name).await?;
        let (value, theirs) = read_hello(&mut rx).await?;
        tx.write_all(&mine).await?;
        let offer = Offer {
            code: code((own, &mine), (&cert, &value)),
            name: theirs,
            fingerprint: certificate_fingerprint(&cert),
        };
        Result::Ok((tx, rx, offer))
    }
    .await;
    match greeted {
        Ok((tx, rx, offer)) => Ok(Link {
            connection,
            tx,
            rx,
            offer,
            cert,
        }),
        Err(error) => Err(match connection.close_reason() {
            Some(reason) => reason.into(),
            None => error,
        }),
    }
}

/// Whatever does not speak this protocol is ignored. The first computer that does gets the one
/// question to the user.
async fn accept(endpoint: &Endpoint, own: &[u8], name: &str, wait: Duration) -> Result<Link> {
    let deadline = tokio::time::sleep(wait);
    tokio::pin!(deadline);
    let mut pending = JoinSet::new();
    let own: Arc<[u8]> = own.into();
    let name: Arc<str> = name.into();
    loop {
        tokio::select! {
            incoming = endpoint.accept(), if pending.len() < MAX_PENDING => {
                let incoming = incoming.ok_or_else(|| Error::other("listener closed"))?;
                pending.spawn(timeout(STEP, greet_client(incoming, own.clone(), name.clone())));
            }
            Some(finished) = pending.join_next() => {
                if let Ok(Ok(Ok(link))) = finished {
                    return Ok(link);
                }
            }
            _ = &mut deadline => return Err(denied("no device connected in time")),
        }
    }
}

async fn reach(endpoint: &Endpoint, address: SocketAddr, own: &[u8], name: &str) -> Result<Link> {
    let result = timeout(STEP, greet_server(endpoint, address, own, name))
        .await
        .map_err(|_| Error::new(ErrorKind::TimedOut, "the other device did not answer"))?;
    result.map_err(|error| match error.downcast_ref::<ConnectionError>() {
        // An older or newer NEXUS does not speak this protocol.
        Some(ConnectionError::TransportError(_) | ConnectionError::ConnectionClosed(_)) => {
            denied("the other device needs the same version of NEXUS")
        }
        _ => error,
    })
}

async fn agree<F: Future<Output = bool>>(
    link: Link,
    approve: impl FnOnce(Offer) -> F,
    save: impl FnOnce(&[u8], &str) -> Result<String>,
) -> Result<Paired> {
    let Link {
        connection,
        mut tx,
        mut rx,
        offer,
        cert,
    } = link;
    let actual = offer.fingerprint.clone();
    let name = offer.name.clone();

    // Ask locally while watching the peer, so a refusal there ends the prompt here.
    let local = async {
        let approved = timeout(APPROVAL, approve(offer)).await.unwrap_or(false);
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
    let saved = save(&cert, &actual)?;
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
    Ok(Paired {
        fingerprint: saved,
        name,
        address: connection.remote_address().ip(),
    })
}

async fn close(endpoint: Endpoint) {
    endpoint.close(0u32.into(), b"");
    let _ = timeout(Duration::from_secs(2), endpoint.wait_idle()).await;
}

pub async fn listen<F: Future<Output = bool>>(
    port: u16,
    name: &str,
    approve: impl FnOnce(Offer) -> F,
) -> Result<Paired> {
    let bind = (Ipv4Addr::UNSPECIFIED, port).into();
    let identity = stored_identity()?;
    let own = identity.cert.clone();
    let endpoint = server(identity, bind)?;
    println!(
        "Pairing on UDP {}. Waiting for the other device.",
        endpoint.local_addr()?.port()
    );
    let result = match accept(&endpoint, &own, name, WAIT).await {
        Ok(link) => agree(link, approve, trust::add_certificate).await,
        Err(error) => Err(error),
    };
    close(endpoint).await;
    result
}

pub async fn connect<F: Future<Output = bool>>(
    address: SocketAddr,
    name: &str,
    approve: impl FnOnce(Offer) -> F,
) -> Result<Paired> {
    let identity = stored_identity()?;
    let own = identity.cert.clone();
    let tls = client_tls(identity)?;
    let endpoint = client(tls, any_address(address))?;
    let result = match reach(&endpoint, address, &own, name).await {
        Ok(link) => agree(link, approve, trust::add_certificate).await,
        Err(error) => Err(error),
    };
    close(endpoint).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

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
    fn caller(identity: &Identity) -> Result<Endpoint> {
        client(client_tls(copy(identity))?, LOCAL.into())
    }
    async fn linked(a: &Identity, b: &Identity) -> Result<(Endpoint, Endpoint, Link, Link)> {
        let listener = server(copy(a), LOCAL.into())?;
        let caller = caller(b)?;
        let address = listener.local_addr()?;
        let (left, right) = tokio::try_join!(
            accept(&listener, &a.cert, "Left", STEP),
            reach(&caller, address, &b.cert, "Right\u{202e}\n")
        )?;
        Ok((listener, caller, left, right))
    }

    #[tokio::test]
    async fn both_see_the_same_number_and_the_other_name() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3 {
            let (_listener, _caller, left, right) = linked(&a, &b).await?;
            assert_eq!(left.offer.code, right.offer.code);
            assert_eq!(left.offer.code.len(), 6);
            assert_eq!(
                (left.offer.name.as_str(), right.offer.name.as_str()),
                ("Right", "Left")
            );
            assert_eq!(left.offer.fingerprint, fingerprint(&b));
            assert_eq!(right.offer.fingerprint, fingerprint(&a));
            seen.insert(left.offer.code);
        }
        assert!(seen.len() > 1, "a new attempt needs a new number");
        Ok(())
    }

    #[test]
    fn every_part_changes_the_number() {
        let (x, y) = ([1u8; 32], [2u8; 32]);
        let right = code((b"a", &x), (b"b", &y));
        for wrong in [
            code((b"m", &x), (b"b", &y)),
            code((b"a", &x), (b"m", &y)),
            code((b"a", &y), (b"b", &y)),
            code((b"a", &x), (b"b", &x)),
            code((b"b", &y), (b"a", &x)),
        ] {
            assert_ne!(right, wrong);
        }
    }

    #[tokio::test]
    async fn somebody_in_between_cannot_show_the_same_number() -> Result<()> {
        let (a, b, middle) = (
            Identity::temporary()?,
            Identity::temporary()?,
            Identity::temporary()?,
        );
        let (_l1, _c1, left, _) = linked(&a, &middle).await?;
        let (_l2, _c2, _, right) = linked(&middle, &b).await?;
        assert_ne!(left.offer.code, right.offer.code);
        assert_ne!(right.offer.fingerprint, fingerprint(&a));
        Ok(())
    }

    #[tokio::test]
    async fn a_random_value_that_was_not_promised_is_refused() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let listener = server(copy(&a), LOCAL.into())?;
        let caller = caller(&b)?;
        let address = listener.local_addr()?;
        let cheat = async {
            let connection = caller.connect(address, "localhost")?.await?;
            let (mut tx, mut rx) = connection.open_bi().await?;
            send_hello(&mut tx, &commitment(&[1; 32]), "Cheat").await?;
            read_hello(&mut rx).await?;
            tx.write_all(&[2; 32]).await?;
            connection.closed().await;
            Result::Ok(())
        };
        let (accepted, _) = tokio::join!(
            accept(&listener, &a.cert, "Left", Duration::from_secs(1)),
            timeout(Duration::from_secs(2), cheat)
        );
        assert!(accepted.is_err());
        Ok(())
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
            let asked = Mutex::new(Vec::new());
            let ask = |answer: bool| {
                let asked = &asked;
                move |offer: Offer| async move {
                    asked.lock().unwrap().push(offer.code);
                    answer
                }
            };
            let (x, y) = tokio::join!(
                agree(left, ask(first), save),
                agree(right, ask(second), save),
            );
            if first && second {
                let (x, y) = (x?, y?);
                assert_eq!(
                    (x.fingerprint, y.fingerprint),
                    (fingerprint(&b), fingerprint(&a))
                );
                assert_eq!((x.name.as_str(), y.name.as_str()), ("Right", "Left"));
                assert_eq!(x.address, IpAddr::from([127, 0, 0, 1]));
                assert_eq!(saves.load(Ordering::SeqCst), 2);
                let asked = asked.lock().unwrap();
                assert_eq!(asked[0], asked[1]);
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
    async fn another_version_is_named_and_does_not_end_the_wait() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let listener = server(copy(&a), LOCAL.into())?;
        let address = listener.local_addr()?;
        let attempts = async {
            let mut tls = client_tls(copy(&b))?;
            tls.alpn_protocols = vec![b"nexus-pairing/1".to_vec()];
            let config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
            let mut old = Endpoint::client(LOCAL.into())?;
            old.set_default_client_config(config);
            let error = reach(&old, address, &b.cert, "Old").await.err().unwrap();
            assert!(error.to_string().contains("same version"), "{error}");
            let caller = caller(&b)?;
            let link = reach(&caller, address, &b.cert, "New").await?;
            Ok((caller, link))
        };
        tokio::try_join!(accept(&listener, &a.cert, "Left", STEP), attempts)?;
        Ok(())
    }

    #[tokio::test]
    async fn copied_certificate_without_its_key_is_rejected() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let attacker = Identity::temporary()?;
        let listener = server(copy(&a), LOCAL.into())?;
        let verifier = unknown();
        let key = verifier
            .provider
            .key_provider
            .load_private_key(attacker.key.into())?;
        let forged = rustls::sign::CertifiedKey::new(vec![b.cert.clone()], key);
        let tls = rustls::ClientConfig::builder_with_provider(verifier.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_cert_resolver(Arc::new(rustls::sign::SingleCertAndKey::from(forged)));
        let caller = client(tls, LOCAL.into())?;
        let address = listener.local_addr()?;
        let (accepted, reached) = tokio::join!(
            accept(&listener, &a.cert, "Left", Duration::from_secs(1)),
            reach(&caller, address, &b.cert, "Forged")
        );
        assert!(accepted.is_err() && reached.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_computer_does_not_pair_with_itself() -> Result<()> {
        let a = Identity::temporary()?;
        assert!(linked(&a, &copy(&a)).await.is_err());
        Ok(())
    }
}
