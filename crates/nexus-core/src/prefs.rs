//! What the user chose in the settings, apart from the name. A file of its own, next to it, so that
//! an earlier version can still read the name.
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::Duration};

/// After how many minutes without input a session may end by itself.
pub const IDLE: [u32; 5] = [5, 15, 30, 60, 120];
const LARGEST: u64 = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Say so when another device connects, sees this screen or writes.
    pub notify: bool,
    /// One of `IDLE`, or 0 for never.
    pub idle: u32,
    /// Keep the last texts that were copied, until NEXUS ends.
    pub copies: bool,
    /// Which keys open the screen of another computer from anywhere, or 0 for none.
    pub shortcut: u32,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            notify: true,
            idle: 0,
            // Passwords may be among them.
            copies: false,
            shortcut: 0,
        }
    }
}
impl Prefs {
    pub fn idle(&self) -> Option<Duration> {
        let known = IDLE.contains(&self.idle);
        known.then(|| Duration::from_secs(u64::from(self.idle) * 60))
    }
    /// The usual ones if there is no file, or none that makes sense.
    pub fn load(path: &Path) -> Self {
        if std::fs::metadata(path).is_ok_and(|about| about.len() > LARGEST) {
            return Self::default();
        }
        let bytes = std::fs::read(path).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::config::replace(path, &serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_stay_and_nonsense_is_the_usual() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("nexus-prefs-{}", std::process::id()));
        let path = folder.join("settings.json");
        assert_eq!(Prefs::load(&path), Prefs::default());
        let chosen = Prefs {
            notify: false,
            idle: 15,
            copies: true,
            shortcut: 2,
        };
        chosen.save(&path)?;
        assert_eq!(Prefs::load(&path), chosen);
        assert_eq!(chosen.idle(), Some(Duration::from_secs(900)));
        // A later version may know more, and this one may lack something.
        std::fs::write(&path, r#"{"idle":7,"more":1}"#)?;
        let read = Prefs::load(&path);
        assert!(read.notify && read.idle().is_none());
        assert!(!read.copies && read.shortcut == 0);
        std::fs::write(&path, "nonsense")?;
        assert_eq!(Prefs::load(&path), Prefs::default());
        std::fs::remove_dir_all(folder)
    }
}
