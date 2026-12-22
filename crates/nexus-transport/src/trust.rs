//! Explicit certificate exchange for pre-pairing diagnostics.
use super::{
    identity::{certificate_fingerprint, stored_identity},
    Result,
};
use rustls::{pki_types::CertificateDer, RootCertStore};
use std::{
    fs::{self, OpenOptions},
    io::{Error, ErrorKind, Write},
    path::{Path, PathBuf},
};

fn store_dir() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("NEXUS_TRUST_DIR") {
        return Ok(PathBuf::from(path));
    }
    Ok(nexus_core::config::default_path()?
        .parent()
        .ok_or_else(|| Error::other("missing config directory"))?
        .join("trusted-peers"))
}
pub(super) fn canonical(value: &str) -> Result<String> {
    let compact: String = value.chars().filter(|c| *c != ':').collect();
    if compact.len() != 64 || !compact.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "expected SHA-256 fingerprint with 64 hex digits",
        )
        .into());
    }
    Ok(compact.to_ascii_uppercase())
}
fn cert_path(fingerprint: &str) -> Result<PathBuf> {
    Ok(store_dir()?.join(format!("{}.der", canonical(fingerprint)?)))
}
fn validate_cert(cert: &[u8]) -> Result<String> {
    if !(1..=16_384).contains(&cert.len()) {
        return Err(Error::new(ErrorKind::InvalidData, "invalid certificate length").into());
    }
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(cert.to_vec()))?;
    Ok(certificate_fingerprint(cert))
}

pub fn export(path: &Path) -> Result<String> {
    let identity = stored_identity()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(identity.cert.as_ref())?;
    file.sync_all()?;
    Ok(certificate_fingerprint(identity.cert.as_ref()))
}

pub fn add(path: &Path, expected: &str) -> Result<String> {
    let cert = fs::read(path)?;
    add_certificate(&cert, expected)
}

pub fn add_certificate(cert: &[u8], expected: &str) -> Result<String> {
    let actual = validate_cert(cert)?;
    if canonical(&actual)? != canonical(expected)? {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "certificate fingerprint does not match",
        )
        .into());
    }
    let directory = store_dir()?;
    fs::create_dir_all(&directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
    }
    let path = cert_path(&actual)?;
    // `get` checks the stored bytes against the hash, so success means this exact
    // certificate is already saved. A damaged record falls through and is replaced.
    if get(&actual).is_ok() {
        return Ok(actual);
    }
    // Write to a temporary file, then rename, so a crash cannot leave a partial record.
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(Error::other)?;
    let temporary = directory.join(format!(".peer-{:016x}.tmp", u64::from_be_bytes(random)));
    let result = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(cert)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)?;
        #[cfg(unix)]
        {
            fs::File::open(&directory)?.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result?;
    Ok(actual)
}

pub fn get(fingerprint: &str) -> Result<CertificateDer<'static>> {
    let cert = fs::read(cert_path(fingerprint)?)?;
    let actual = validate_cert(&cert)?;
    if canonical(&actual)? != canonical(fingerprint)? {
        return Err(Error::new(ErrorKind::InvalidData, "trusted certificate changed").into());
    }
    Ok(CertificateDer::from(cert))
}

/// Succeeds only while exactly this certificate is trusted.
pub(super) fn check(cert: &CertificateDer<'_>) -> Result<()> {
    if get(&certificate_fingerprint(cert))?.as_ref() == cert.as_ref() {
        Ok(())
    } else {
        Err(Error::other("peer trust changed").into())
    }
}

pub fn list() -> Result<Vec<String>> {
    let directory = store_dir()?;
    if !directory.exists() {
        return Ok(vec![]);
    }
    let mut peers = Vec::new();
    for item in fs::read_dir(directory)? {
        let path = item?.path();
        if path.extension().is_some_and(|extension| extension == "der") {
            let name = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or_else(|| Error::new(ErrorKind::InvalidData, "invalid peer filename"))?;
            // A damaged record grants no trust and must not block the other peers.
            match get(name) {
                Ok(_) => peers.push(name.to_owned()),
                Err(error) => eprintln!("Ignoring damaged trust record {name}: {error}"),
            }
        }
    }
    peers.sort();
    Ok(peers)
}

fn unattended_path(fingerprint: &str) -> Result<PathBuf> {
    Ok(cert_path(fingerprint)?.with_extension("unattended"))
}

/// Whether the user of this computer lets that one use it without being asked each time.
pub fn unattended(fingerprint: &str) -> bool {
    get(fingerprint).is_ok() && unattended_path(fingerprint).is_ok_and(|path| path.is_file())
}

/// Only for a computer that is trusted already. Ends together with the trust.
pub fn set_unattended(fingerprint: &str, on: bool) -> Result<()> {
    let path = unattended_path(fingerprint)?;
    if on {
        get(fingerprint)?;
        fs::write(path, [])?;
        return Ok(());
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub fn revoke(fingerprint: &str) -> Result<()> {
    // First, so that pairing again never brings it back.
    set_unattended(fingerprint, false)?;
    let path = cert_path(fingerprint)?;
    fs::remove_file(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_fingerprints() {
        for value in ["", "../x", "0", "zz"].iter() {
            assert!(canonical(value).is_err());
        }
    }
    #[test]
    fn damaged_record_is_skipped_and_replaced() -> Result<()> {
        let directory = std::env::temp_dir().join(format!("nexus-trust-{}", std::process::id()));
        fs::create_dir_all(&directory)?;
        std::env::set_var("NEXUS_TRUST_DIR", &directory);
        let cert = crate::Identity::temporary()?.cert;
        let fingerprint = certificate_fingerprint(cert.as_ref());
        fs::write(cert_path(&fingerprint)?, b"partial")?;
        assert!(list()?.is_empty());
        add_certificate(cert.as_ref(), &fingerprint)?;
        assert_eq!(list()?, vec![canonical(&fingerprint)?]);
        assert!(!unattended(&fingerprint));
        set_unattended(&fingerprint, false)?;
        set_unattended(&fingerprint, true)?;
        assert!(unattended(&fingerprint));
        assert_eq!(list()?, vec![canonical(&fingerprint)?]);
        revoke(&fingerprint)?;
        assert!(!unattended(&fingerprint));
        assert!(set_unattended(&fingerprint, true).is_err());
        // Trust that comes back does not bring it along.
        add_certificate(cert.as_ref(), &fingerprint)?;
        assert!(!unattended(&fingerprint));
        revoke(&fingerprint)?;
        assert!(get(&fingerprint).is_err());
        assert_eq!(fs::read_dir(&directory)?.count(), 0);
        std::env::remove_var("NEXUS_TRUST_DIR");
        fs::remove_dir(directory)?;
        Ok(())
    }
}
