//! The folders of this computer, as a phone gets to see them.
use crate::ToPhone;
use nexus_core::change::{hidden, on_a_disk};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::task::JoinHandle;

type Said<T> = Result<T, String>;

/// What is in a folder of this computer.
pub struct Folder {
    /// Its whole name, or empty where one begins.
    pub folder: String,
    pub parent: String,
    pub entries: Vec<Entry>,
    /// There may be more than these.
    pub more: bool,
}
pub struct Entry {
    pub name: String,
    pub path: String,
    pub folder: bool,
    pub size: u64,
}

/// One entry in a message. Names are short, because many have to fit.
#[derive(Debug, Serialize)]
pub(crate) struct Item {
    n: String,
    /// Where it is, if it is not simply in this folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    p: Option<String>,
    /// In bytes. Absent for folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    s: Option<u64>,
}

/// What the entries of one message may take, in bytes. A sealed message has at most 65,535.
const ROOM: usize = 48 * 1024;

/// What a phone means by these two. Absent for where one begins.
pub(crate) fn place(folder: &str, name: &str) -> Said<Option<PathBuf>> {
    match (folder, name) {
        ("", "") => Ok(None),
        (folder, "") => on_a_disk(folder).map(Some),
        // Again, because a name could be a path of its own.
        (folder, name) => {
            let whole = on_a_disk(folder)?.join(name);
            on_a_disk(whole.to_str().ok_or("there is no such folder")?).map(Some)
        }
    }
}

/// As many entries as fit into one message.
pub(crate) fn page(found: Folder, from: u32) -> ToPhone {
    let Folder {
        folder,
        parent,
        entries,
        ..
    } = found;
    let all = entries.len();
    let first = from as usize;
    let page = fit(&folder, entries.into_iter().skip(first));
    ToPhone::Folder {
        folder,
        parent,
        from,
        more: !page.is_empty() && first + page.len() < all,
        entries: page,
    }
}
/// What a search found, as far as it fits into one message.
pub(crate) fn found(found: Folder, words: String) -> ToPhone {
    let all = found.entries.len();
    // They are from anywhere inside, so each has to say where it is.
    let entries = fit("", found.entries.into_iter());
    ToPhone::Found {
        folder: found.folder,
        words,
        more: found.more || entries.len() < all,
        entries,
    }
}
fn fit(folder: &str, entries: impl Iterator<Item = Entry>) -> Vec<Item> {
    let mut room = ROOM;
    let mut page = Vec::new();
    for entry in entries {
        let usual = Path::new(folder).join(&entry.name);
        let item = Item {
            p: (folder.is_empty() || usual != Path::new(&entry.path)).then_some(entry.path),
            s: (!entry.folder).then_some(entry.size),
            n: entry.name,
        };
        let size = serde_json::to_vec(&item).map_or(0, |bytes| bytes.len() + 1);
        if size > room {
            break;
        }
        room -= size;
        page.push(item);
    }
    page
}

/// How many files a folder may have to be sent at once, and how many things are looked at.
pub(crate) const MOST: usize = 1_000;
const MOST_SEEN: usize = 20_000;

/// The files in a folder and all inside, each with the folders that it belongs into. Follows no
/// links, and leaves out what is hidden.
pub(crate) fn files_in(whole: &Path) -> Said<Vec<(PathBuf, String)>> {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().replace([':', '/', '\\'], "")
    };
    let mut next = VecDeque::from([(whole.to_owned(), name(whole))]);
    let (mut files, mut seen) = (Vec::new(), 0);
    while let Some((folder, within)) = next.pop_front() {
        let inside = std::fs::read_dir(&folder)
            .map_err(|_| format!("the computer cannot look into {}", name(&folder)))?;
        for entry in inside.flatten() {
            seen += 1;
            let path = entry.path();
            // Of a link itself, which is then neither.
            let Ok(about) = entry.metadata() else {
                continue;
            };
            if hidden(&entry.file_name().to_string_lossy(), &about) {
                continue;
            }
            if about.is_dir() {
                let within = format!("{within}/{}", name(&path));
                next.push_back((path, within));
            } else if about.is_file() {
                files.push((path, within.clone()));
            }
            if files.len() > MOST || seen > MOST_SEEN {
                return Err(format!("it has more than {MOST} files. Take parts of it"));
            }
        }
    }
    if files.is_empty() {
        return Err("there are no files in it".into());
    }
    files.sort();
    Ok(files)
}

/// The folder that is being looked into. A disk may have to wake up, and macOS may ask someone
/// first, so the pointer goes on meanwhile.
#[derive(Default)]
pub(crate) struct Looking {
    work: Option<JoinHandle<ToPhone>>,
    /// Ends a search early. Absent for a folder, which cannot be hurried.
    stop: Option<Arc<AtomicBool>>,
}
impl Looking {
    /// Looks into a folder. False while the one before still takes its time.
    pub(crate) fn begin(&mut self, look: impl FnOnce() -> ToPhone + Send + 'static) -> bool {
        if !self.make_room() {
            return false;
        }
        self.work = Some(tokio::task::spawn_blocking(look));
        true
    }
    /// The same for a search, which gives way to whatever is asked next.
    pub(crate) fn search(
        &mut self,
        search: impl FnOnce(&AtomicBool) -> ToPhone + Send + 'static,
    ) -> bool {
        if !self.make_room() {
            return false;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.work = Some(tokio::task::spawn_blocking(move || search(&stop)));
        true
    }
    fn make_room(&mut self) -> bool {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
            self.work = None;
        }
        self.work.is_none()
    }
    pub(crate) async fn next(&mut self) -> ToPhone {
        let Some(looking) = &mut self.work else {
            return std::future::pending().await;
        };
        let found = looking.await;
        (self.work, self.stop) = (None, None);
        found.unwrap_or_else(|_| ToPhone::NoFolder {
            s: "The computer could not look there.".into(),
        })
    }
}
/// The phone left.
impl Drop for Looking {
    fn drop(&mut self) {
        self.make_room();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_folder_comes_in_parts_that_fit() {
        let folder = std::env::temp_dir();
        let whole = |name: &str| folder.join(name).to_str().unwrap().to_owned();
        let found = || Folder {
            folder: folder.to_str().unwrap().into(),
            parent: String::new(),
            entries: (0..2_000)
                .map(|number| {
                    // Each control character takes six bytes in JSON.
                    let name = format!("{number}{}", "\u{1}".repeat(10));
                    Entry {
                        path: whole(&name),
                        name,
                        folder: number == 0,
                        size: number,
                    }
                })
                .collect(),
            more: false,
        };
        let (mut from, mut rounds) = (0, 0);
        loop {
            let message = page(found(), from);
            let size = serde_json::to_vec(&message).unwrap().len();
            assert!(size < 65_000, "{size}");
            let ToPhone::Folder { entries, more, .. } = message else {
                panic!("no folder");
            };
            assert!(entries.iter().all(|item| item.p.is_none()));
            assert_eq!(entries[0].s.is_none(), from == 0);
            assert!(entries[0].n.starts_with(&from.to_string()));
            from += entries.len() as u32;
            rounds += 1;
            if !more {
                break;
            }
        }
        assert!(from == 2_000 && rounds > 1);
        let ToPhone::Folder { entries, more, .. } = page(found(), 9_999) else {
            panic!("no folder");
        };
        assert!(entries.is_empty() && !more);
    }

    #[test]
    fn a_whole_folder_brings_its_folders_along() {
        let folder = tempfile::tempdir().unwrap();
        let trip = folder.path().join("Trip");
        std::fs::create_dir_all(trip.join("Day 1/Morning")).unwrap();
        std::fs::create_dir(trip.join("Empty")).unwrap();
        assert!(files_in(&trip).is_err());
        for name in ["plan.txt", "Day 1/a.jpg", "Day 1/Morning/b.jpg"] {
            std::fs::write(trip.join(name), "x").unwrap();
        }
        #[cfg(unix)]
        {
            std::fs::write(trip.join(".secret"), "x").unwrap();
            // Would go round for ever.
            std::os::unix::fs::symlink(&trip, trip.join("again")).unwrap();
        }
        let found = files_in(&trip).unwrap();
        let mut found: Vec<_> = found
            .iter()
            .map(|(path, within)| {
                let name = path.file_name().unwrap().to_str().unwrap();
                (name, within.as_str())
            })
            .collect();
        found.sort();
        let wanted = [
            ("a.jpg", "Trip/Day 1"),
            ("b.jpg", "Trip/Day 1/Morning"),
            ("plan.txt", "Trip"),
        ];
        assert_eq!(found, wanted);
        for number in 0..MOST {
            std::fs::write(trip.join(number.to_string()), "").unwrap();
        }
        assert!(files_in(&trip).unwrap_err().contains("more than"));
        assert!(files_in(&trip.join("none")).is_err());
    }

    #[tokio::test]
    async fn a_search_gives_way_but_a_folder_does_not() {
        let (done, stopped) = std::sync::mpsc::channel();
        let answer = |s: &str| ToPhone::NoFolder { s: s.into() };
        let mut looking = Looking::default();
        let forever = move |stop: &AtomicBool| {
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            done.send(()).unwrap();
            answer("late")
        };
        assert!(looking.search(forever.clone()));
        let (open, wait) = std::sync::mpsc::channel::<()>();
        assert!(looking.begin(move || {
            let _ = wait.recv();
            answer("folder")
        }));
        stopped
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(!looking.begin(move || answer("another")));
        assert!(!looking.search(move |_| answer("another")));
        drop(open);
        let ToPhone::NoFolder { s } = looking.next().await else {
            panic!("no answer");
        };
        assert_eq!(s, "folder");
        // Leaving ends it too.
        assert!(looking.search(forever));
        drop(looking);
        stopped
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn a_phone_can_only_name_places_on_a_disk() {
        let here = std::env::temp_dir();
        let text = here.to_str().unwrap();
        assert_eq!(place("", ""), Ok(None));
        assert_eq!(place(text, ""), Ok(Some(here.clone())));
        assert_eq!(place(text, "a.txt"), Ok(Some(here.join("a.txt"))));
        for (folder, name) in [("", "a.txt"), ("Documents", ""), ("\\\\server\\share", "a")] {
            assert!(place(folder, name).is_err(), "{folder} {name}");
        }
        #[cfg(windows)]
        assert!(place(text, "\\\\server\\share\\a").is_err());
    }
}
