//! Persistent local identity. The secret stays in the operating system credential store.
use super::{Identity, Result};
#[cfg(any(target_os = "macos", windows, test))]
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::io::{Error, ErrorKind};

#[cfg(any(target_os = "macos", windows))]
const SERVICE: &str = "org.nexus.local.identity.v1";
#[cfg(any(target_os = "macos", windows))]
const ACCOUNT: &str = "device";

#[cfg(any(target_os = "macos", windows, test))]
fn encode(identity: &Identity) -> Vec<u8> {
    let certificate = identity.cert.as_ref();
    let private_key = identity.key.secret_pkcs8_der();
    let mut value = Vec::with_capacity(8 + certificate.len() + private_key.len());
    value.extend_from_slice(&(certificate.len() as u32).to_be_bytes());
    value.extend_from_slice(certificate);
    value.extend_from_slice(&(private_key.len() as u32).to_be_bytes());
    value.extend_from_slice(private_key);
    value
}

#[cfg(any(target_os = "macos", windows, test))]
fn decode(value: &[u8]) -> Result<Identity> {
    let malformed = || Error::new(ErrorKind::InvalidData, "invalid stored identity");
    let (cert_len, rest) = value.split_first_chunk::<4>().ok_or_else(malformed)?;
    let cert_len = u32::from_be_bytes(*cert_len) as usize;
    if !(1..=16_384).contains(&cert_len) || rest.len() < cert_len + 4 {
        return Err(malformed().into());
    }
    let (cert, rest) = rest.split_at(cert_len);
    let (key_len, key) = rest.split_first_chunk::<4>().ok_or_else(malformed)?;
    let key_len = u32::from_be_bytes(*key_len) as usize;
    if !(1..=16_384).contains(&key_len) || key.len() != key_len {
        return Err(malformed().into());
    }
    Ok(Identity {
        cert: CertificateDer::from(cert.to_vec()),
        key: PrivatePkcs8KeyDer::from(key.to_vec()),
    })
}

pub(super) fn certificate_fingerprint(cert: &[u8]) -> String {
    let digest = Sha256::digest(cert);
    digest
        .chunks(2)
        .map(|part| format!("{:02X}{:02X}", part[0], part[1]))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(any(target_os = "macos", windows))]
fn entry() -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, ACCOUNT)?)
}

/// The identity after its first successful read. Every macOS Keychain read can show a system
/// prompt, so one process reads it once. The lock also stops parallel prompts.
#[cfg(any(target_os = "macos", windows))]
static LOADED: std::sync::Mutex<Option<Identity>> = std::sync::Mutex::new(None);

#[cfg(any(target_os = "macos", windows, test))]
fn load_once(
    slot: &std::sync::Mutex<Option<Identity>>,
    read: impl FnOnce() -> Result<Option<Identity>>,
) -> Result<Option<Identity>> {
    let mut slot = slot.lock().unwrap_or_else(|error| error.into_inner());
    if slot.is_none() {
        *slot = read()?;
    }
    Ok(slot.as_ref().map(|identity| Identity {
        cert: identity.cert.clone(),
        key: identity.key.clone_key(),
    }))
}

#[cfg(any(target_os = "macos", windows))]
fn read_store() -> Result<Option<Identity>> {
    match entry()?.get_secret() {
        Ok(value) => Ok(Some(decode(&value)?)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Create an identity only when explicitly requested. Never replace a stored identity.
#[cfg(any(target_os = "macos", windows))]
pub fn init_identity() -> Result<String> {
    let identity = load_once(&LOADED, || {
        if let Some(existing) = read_store()? {
            return Ok(Some(existing));
        }
        let identity = Identity::temporary()?;
        entry()?.set_secret(&encode(&identity))?;
        let saved = read_store()?;
        if saved.as_ref().map(|saved| &saved.cert) != Some(&identity.cert) {
            return Err(Error::other("identity changed during initialization").into());
        }
        Ok(saved)
    })?;
    identity
        .map(|identity| certificate_fingerprint(identity.cert.as_ref()))
        .ok_or_else(|| Error::other("identity was not saved").into())
}

#[cfg(any(target_os = "macos", windows))]
pub(super) fn stored_identity() -> Result<Identity> {
    load_once(&LOADED, read_store)?.ok_or_else(|| {
        Error::new(
            ErrorKind::NotFound,
            "no identity yet; run `nexus identity init`",
        )
        .into()
    })
}

#[cfg(any(target_os = "macos", windows))]
pub fn identity_fingerprint() -> Result<String> {
    Ok(certificate_fingerprint(stored_identity()?.cert.as_ref()))
}

/// The saved fingerprint, or `None` when no identity has been created yet.
#[cfg(any(target_os = "macos", windows))]
pub fn find_identity() -> Result<Option<String>> {
    Ok(load_once(&LOADED, read_store)?
        .map(|identity| certificate_fingerprint(identity.cert.as_ref())))
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn find_identity() -> Result<Option<String>> {
    identity_fingerprint().map(Some)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn stored_identity() -> Result<Identity> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "credential store adapter is pending for this platform",
    )
    .into())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn init_identity() -> Result<String> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "credential store adapter is pending for this platform",
    )
    .into())
}
#[cfg(not(any(target_os = "macos", windows)))]
pub fn identity_fingerprint() -> Result<String> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "credential store adapter is pending for this platform",
    )
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_reject_corruption() -> Result<()> {
        let identity = Identity::temporary()?;
        let encoded = encode(&identity);
        let decoded = decode(&encoded)?;
        assert_eq!(
            certificate_fingerprint(identity.cert.as_ref()),
            certificate_fingerprint(decoded.cert.as_ref())
        );
        for bad in [vec![], vec![255; 8], encoded[..encoded.len() - 1].to_vec()] {
            assert!(decode(&bad).is_err());
        }
        Ok(())
    }
    #[test]
    fn identity_is_read_once_but_failures_are_retried() -> Result<()> {
        let slot = std::sync::Mutex::new(None);
        assert!(load_once(&slot, || Err(Error::other("denied").into())).is_err());
        assert!(load_once(&slot, || Ok(None))?.is_none());
        let first = load_once(&slot, || Identity::temporary().map(Some))?.unwrap();
        let second = load_once(&slot, || panic!("must not read again"))?.unwrap();
        assert_eq!(first.cert, second.cert);
        Ok(())
    }
}
