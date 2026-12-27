//! The folders of this computer, as a phone gets to see them.
use crate::ToPhone;
use nexus_core::change::on_a_disk;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tokio::task::JoinHandle;

type Said<T> = Result<T, String>;

/// What is in a folder of this computer.
pub struct Folder {
    /// Its whole name, or empty where one begins.
    pub folder: String,
    pub parent: String,
    pub entries: Vec<Entry>,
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
    } = found;
    let all = entries.len();
    let first = from as usize;
    let mut room = ROOM;
    let mut page = Vec::new();
    for entry in entries.into_iter().skip(first) {
        let usual = Path::new(&folder).join(&entry.name);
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
    ToPhone::Folder {
        folder,
        parent,
        from,
        more: !page.is_empty() && first + page.len() < all,
        entries: page,
    }
}

/// The folder that is being looked into. A disk may have to wake up, and macOS may ask someone
/// first, so the pointer goes on meanwhile.
#[derive(Default)]
pub(crate) struct Looking(Option<JoinHandle<ToPhone>>);
impl Looking {
    /// False while the one before still takes its time.
    pub(crate) fn begin(&mut self, look: impl FnOnce() -> ToPhone + Send + 'static) -> bool {
        if self.0.is_some() {
            return false;
        }
        self.0 = Some(tokio::task::spawn_blocking(look));
        true
    }
    pub(crate) async fn next(&mut self) -> ToPhone {
        let Some(looking) = &mut self.0 else {
            return std::future::pending().await;
        };
        let found = looking.await;
        self.0 = None;
        found.unwrap_or_else(|_| ToPhone::NoFolder {
            s: "The computer could not look there.".into(),
        })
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
