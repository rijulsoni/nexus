use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub display_name: String,
}

impl Config {
    pub fn new(display_name: String) -> io::Result<Self> {
        let config = Self {
            version: 1,
            display_name,
        };
        config.validate()?;
        Ok(config)
    }
    fn validate(&self) -> io::Result<()> {
        if self.version != 1
            || self.display_name.trim().is_empty()
            || self.display_name.len() > 64
            || self.display_name.chars().any(char::is_control)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid configuration",
            ));
        }
        Ok(())
    }
}

pub fn default_path() -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Ok(PathBuf::from(
            env::var_os("HOME")
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is unset"))?,
        )
        .join("Library/Application Support/Nexus/config.json"))
    }
    #[cfg(target_os = "windows")]
    {
        Ok(PathBuf::from(
            env::var_os("APPDATA")
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is unset"))?,
        )
        .join("Nexus/config.json"))
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config")
            });
        Ok(base.join("nexus/config.json"))
    }
}

pub fn load(path: &Path) -> io::Result<Config> {
    let bytes = fs::read(path)?;
    if bytes.len() > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "configuration is too large",
        ));
    }
    let config: Config = serde_json::from_slice(&bytes)?;
    config
        .validate()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(config)
}

pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    config.validate()?;
    replace(path, &serde_json::to_vec_pretty(config)?)
}

/// Writes a file that only this user can read. Whatever happens, either the old or the new one is
/// there, whole.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "configuration has no parent directory",
        )
    })?;
    fs::create_dir_all(parent)?;
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let temporary = parent.join(format!(".config-{:016x}.tmp", u64::from_be_bytes(random)));
    let result = (|| -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        {
            fs::File::open(parent)?.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_update_preserves_valid_config() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("nexus-config-{}", std::process::id()));
        let path = dir.join("config.json");
        save(&path, &Config::new("First".into())?)?;
        save(&path, &Config::new("Second".into())?)?;
        assert_eq!(load(&path)?.display_name, "Second");
        assert!(Config::new(" ".into()).is_err());
        assert_eq!(load(&path)?.display_name, "Second");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
