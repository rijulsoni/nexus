//! What other computers did with this one, for the user to look back at. It stays on this computer,
//! in a file with one entry per line. Never what was typed or copied.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// How many entries stay when the file has grown too large, and how many are shown.
pub const KEPT: usize = 500;
/// How large the file may grow, in bytes.
const LARGEST: u64 = 512 * 1024;
/// How many names an entry has, and how long each may be. They come from other computers.
const NAMES: usize = 5;
const LONGEST_NAME: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum What {
    Connected,
    Disconnected,
    /// It sees the screen and can use it.
    Watching,
    /// It sees the screen, and that is all.
    Seeing,
    /// It uses the keyboard and mouse here.
    Controlling,
    /// The end of either.
    Ended,
    /// The end of `Seeing`. Or a phone no longer sees the screen, but may still control this
    /// computer.
    Unwatched,
    /// It looked into folders.
    Looked,
    /// It asked for files, and they were offered to it.
    Took(Names),
    /// Files that were sent from here arrived there.
    Sent(Names),
    /// Files from there arrived here.
    Got(Names),
    /// It made folders here, gave files other names, or put some in the Trash.
    Made(Names),
    Renamed(Names),
    Trashed(Names),
    /// It closed programs here.
    Closed(Names),
    Locked,
    Slept,
    Restarted,
    /// It hid the screen from whoever is here.
    Hid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub names: Vec<String>,
    /// Of all, also those without a name here.
    pub count: usize,
}
impl Names {
    pub fn new(all: Vec<String>) -> Self {
        let clean = |name: &String| {
            let name = name.chars().filter(|c| !c.is_control());
            name.take(LONGEST_NAME).collect()
        };
        Self {
            names: all.iter().take(NAMES).map(clean).collect(),
            count: all.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970.
    pub at: u64,
    /// The fingerprint of the other computer, or `phone:` and a name. And what it was called then.
    pub peer: String,
    pub name: String,
    #[serde(flatten)]
    pub what: What,
}

pub struct History {
    path: PathBuf,
    /// One writer at a time.
    turn: Mutex<()>,
}
impl History {
    pub fn new(path: PathBuf) -> Self {
        let turn = Mutex::new(());
        Self { path, turn }
    }

    pub fn note(&self, entry: &Entry) -> io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::metadata(&self.path).is_ok_and(|about| about.len() > LARGEST) {
            self.shorten()?;
        }
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        open(&self.path, false)?.write_all(&line)
    }

    /// The latest entries, newest first.
    pub fn read(&self) -> io::Result<Vec<Entry>> {
        let _turn = self.turn.lock().unwrap_or_else(|error| error.into_inner());
        let mut entries = self.entries()?;
        // The end of a connection is written a little later than it happened.
        entries.sort_by_key(|entry| entry.at);
        entries.reverse();
        entries.truncate(KEPT);
        Ok(entries)
    }

    pub fn clear(&self) -> io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(|error| error.into_inner());
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// A line that was cut off, or that a later version wrote, is left out.
    fn entries(&self) -> io::Result<Vec<Entry>> {
        let bytes = match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            bytes => bytes?,
        };
        let lines = bytes.split(|byte| *byte == b'\n');
        Ok(lines
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }

    fn shorten(&self) -> io::Result<()> {
        let entries = self.entries()?;
        let mut all = Vec::new();
        for entry in &entries[entries.len().saturating_sub(KEPT)..] {
            serde_json::to_writer(&mut all, entry)?;
            all.push(b'\n');
        }
        let short = self.path.with_extension("tmp");
        open(&short, true)?.write_all(&all)?;
        fs::rename(short, &self.path)
    }
}

/// Only this user may read it.
fn open(path: &Path, afresh: bool) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.create(true);
    if afresh {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Self {
            let name = format!("nexus-history-{}-{name}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
        fn history(&self) -> History {
            History::new(self.0.join("history.jsonl"))
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn entry(at: u64, what: What) -> Entry {
        Entry {
            at,
            peer: "ab".into(),
            name: "Home PC".into(),
            what,
        }
    }

    #[test]
    fn entries_come_back_newest_first_until_cleared() {
        let place = Place::new("order");
        let history = place.history();
        assert_eq!(history.read().unwrap(), []);
        let files = What::Got(Names::new(vec!["a.txt".into(), "b\n\u{1b}.txt".into()]));
        let all = [
            entry(5, What::Connected),
            entry(9, files),
            entry(7, What::Disconnected),
        ];
        for one in &all {
            history.note(one).unwrap();
        }
        // Cut off by a crash.
        let path = place.0.join("history.jsonl");
        open(&path, false).unwrap().write_all(b"{\"at\":1").unwrap();
        let read = place.history().read().unwrap();
        assert_eq!(read, [all[1].clone(), all[2].clone(), all[0].clone()]);
        let What::Got(names) = &read[0].what else {
            panic!("{read:?}")
        };
        assert_eq!((names.names[1].as_str(), names.count), ("b.txt", 2));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        history.clear().unwrap();
        history.clear().unwrap();
        assert_eq!(history.read().unwrap(), []);
    }

    #[test]
    fn it_does_not_grow_without_end() {
        let place = Place::new("size");
        let history = place.history();
        let long = Names::new(vec!["x".repeat(4000); 900]);
        assert_eq!((long.names.len(), long.count), (NAMES, 900));
        for at in 0..1500 {
            history.note(&entry(at, What::Took(long.clone()))).unwrap();
        }
        let size = fs::metadata(place.0.join("history.jsonl")).unwrap().len();
        assert!(size < LARGEST + 2048, "{size}");
        let read = history.read().unwrap();
        assert_eq!((read.len(), read[0].at), (KEPT, 1499));
    }
}
