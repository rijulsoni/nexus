//! Looking through the folders of another computer, over a session, and asking for files from
//! there, or to lock, sleep, restart or hide its screen. Whether that is allowed is up to the computer that is asked. The files then come as
//! an offer (`transfer`) with the key that the question named, so nobody has to agree again.
use super::{Error, Result};
use nexus_core::Power;
use prost::{Message, Oneof};
use quinn::{Connection, RecvStream};
use std::{
    collections::HashMap,
    future::Future,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, UNIX_EPOCH},
};
use tokio::{
    sync::{oneshot, Semaphore},
    time::timeout,
};

const ASKS: u8 = b'L';
const TELLS: u8 = b'l';
/// How the streams begin that belong here.
pub const KINDS: [u8; 2] = [ASKS, TELLS];
/// A stream that began with one of them.
pub type Stream = RecvStream;
/// How many entries of a folder are shown.
pub const MOST: usize = 5_000;
/// How many files and folders can be asked for at once.
const MOST_WANTED: usize = 1_000;
const LONGEST: usize = 8 * 1024 * 1024;
const LONGEST_QUESTION: usize = 1024 * 1024;
const STEP: Duration = Duration::from_secs(10);
/// A disk may have to wake up, and macOS may ask someone over there.
const PATIENCE: Duration = Duration::from_secs(30);
/// How many questions are looked into at a time. Others are turned away.
const AT_ONCE: usize = 4;

#[derive(Clone, PartialEq, Message)]
struct Ask {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(oneof = "Question", tags = "2, 3, 4")]
    question: Option<Question>,
}
#[derive(Clone, PartialEq, Oneof)]
enum Question {
    /// What is in this folder. Without a name, where to begin.
    #[prost(string, tag = "2")]
    Folder(String),
    #[prost(message, tag = "3")]
    Files(Wanted),
    /// 1 to lock, 2 to sleep, 3 to restart, 4 to hide the screen there, 5 to show it again.
    #[prost(uint32, tag = "4")]
    Order(u32),
}
/// Files and folders that should be offered with this key.
#[derive(Clone, PartialEq, Message)]
pub struct Wanted {
    #[prost(bytes = "vec", tag = "1")]
    pub key: Vec<u8>,
    #[prost(string, repeated, tag = "2")]
    pub paths: Vec<String>,
}

impl Wanted {
    /// With a new key.
    pub fn new(paths: Vec<String>) -> Said<Self> {
        let mut key = vec![0; 16];
        getrandom::fill(&mut key).map_err(|error| error.to_string())?;
        Ok(Self { key, paths })
    }
}

/// What is in a folder.
#[derive(Clone, PartialEq, Message)]
pub struct Listing {
    /// Its whole name. Empty where one begins.
    #[prost(string, tag = "1")]
    pub folder: String,
    /// The folder that it is in. Empty where one begins.
    #[prost(string, tag = "2")]
    pub parent: String,
    #[prost(message, repeated, tag = "3")]
    pub entries: Vec<Entry>,
    /// There are more than `MOST`.
    #[prost(bool, tag = "4")]
    pub more: bool,
}
#[derive(Clone, PartialEq, Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub path: String,
    #[prost(bool, tag = "3")]
    pub folder: bool,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    /// In seconds since 1970, or 0.
    #[prost(uint64, tag = "5")]
    pub changed: u64,
}
#[derive(Clone, PartialEq, Message)]
struct Tell {
    /// Why not. Empty if all is well.
    #[prost(string, tag = "1")]
    failed: String,
    /// Empty when files were asked for.
    #[prost(message, optional, tag = "2")]
    listing: Option<Listing>,
}

/// What one computer can tell another to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Acts soon after the answer, so that this still gets away.
    Power(Power),
    /// Hide the screen from whoever is there, or no more.
    Hide(bool),
}
impl Order {
    const ALL: [Self; 5] = [
        Self::Power(Power::Lock),
        Self::Power(Power::Sleep),
        Self::Power(Power::Restart),
        Self::Hide(true),
        Self::Hide(false),
    ];
    fn number(self) -> u32 {
        Self::ALL
            .iter()
            .position(|order| *order == self)
            .unwrap_or(0) as u32
            + 1
    }
    fn from_number(number: u32) -> Option<Self> {
        Self::ALL.get(number.checked_sub(1)? as usize).copied()
    }
}

/// How this computer answers.
pub struct Answers<A, L, S, G, P> {
    /// Says why the other computer may not ask.
    pub allowed: A,
    /// It looks into a folder now.
    pub looked: L,
    /// Where it can begin to look.
    pub start: S,
    /// Offers it the files that it wants.
    pub give: G,
    pub obey: P,
}
const UNKNOWN: &str = "the other computer does not know this question";

type Said<T> = std::result::Result<T, String>;
fn lost(_: impl std::fmt::Display) -> String {
    "the connection ended".into()
}

/// Brings answers to the questions they belong to. One for all connections.
#[derive(Clone)]
pub struct Browsing(Arc<Shared>);
struct Shared {
    expected: Mutex<HashMap<Vec<u8>, oneshot::Sender<RecvStream>>>,
    looking: Arc<Semaphore>,
}
impl Default for Browsing {
    fn default() -> Self {
        Self(Arc::new(Shared {
            expected: Mutex::default(),
            looking: Arc::new(Semaphore::new(AT_ONCE)),
        }))
    }
}

async fn read<M: Message + Default>(rx: &mut RecvStream, longest: usize) -> Result<M> {
    let body = rx.read_to_end(longest).await?;
    Ok(M::decode(body.as_slice())?)
}
async fn say(connection: &Connection, kind: u8, id: &[u8], message: &impl Message) -> Result<()> {
    let mut tx = connection.open_uni().await?;
    // The keyboard and the screen go first.
    let _ = tx.set_priority(-1);
    tx.write_all(&[kind]).await?;
    tx.write_all(id).await?;
    tx.write_all(&message.encode_to_vec()).await?;
    tx.finish()?;
    Ok(())
}

impl Browsing {
    fn expected(&self) -> MutexGuard<'_, HashMap<Vec<u8>, oneshot::Sender<RecvStream>>> {
        let expected = self.0.expected.lock();
        expected.unwrap_or_else(|error| error.into_inner())
    }

    async fn ask(&self, connection: &Connection, question: Question) -> Said<Listing> {
        let mut id = vec![0; 16];
        getrandom::fill(&mut id).map_err(|error| error.to_string())?;
        let (answered, answer) = oneshot::channel();
        self.expected().insert(id.clone(), answered);
        /// Forgets the question however this ends.
        struct Forget<'a>(&'a Browsing, Vec<u8>);
        impl Drop for Forget<'_> {
            fn drop(&mut self) {
                self.0.expected().remove(&self.1);
            }
        }
        let _forget = Forget(self, id.clone());
        let question = Ask {
            id,
            question: Some(question),
        };
        let work = async {
            timeout(STEP, say(connection, ASKS, &[], &question))
                .await
                .map_err(lost)?
                .map_err(lost)?;
            let silent = |_| {
                "it did not answer. It may be asking for permission on its screen, or run an \
                 older version of NEXUS"
                    .to_owned()
            };
            // It gives up a little earlier, and says why.
            let mut rx = timeout(PATIENCE + STEP / 2, answer)
                .await
                .map_err(silent)?
                .map_err(lost)?;
            let tell: Tell = timeout(PATIENCE, read(&mut rx, LONGEST))
                .await
                .map_err(lost)?
                .map_err(lost)?;
            if tell.failed.is_empty() {
                return Ok(tell.listing.unwrap_or_default());
            }
            let plain = tell.failed.chars().filter(|c| !c.is_control());
            Err(plain.take(200).collect())
        };
        tokio::select! {
            result = work => result,
            _ = connection.closed() => Err(lost("")),
        }
    }

    /// What is in a folder over there, or where to begin if `folder` is empty.
    pub async fn look(&self, connection: &Connection, folder: &str) -> Said<Listing> {
        let mut listing = self
            .ask(connection, Question::Folder(folder.into()))
            .await?;
        listing.entries.truncate(MOST);
        for entry in &mut listing.entries {
            // Names are only shown. Some characters turn the text around them.
            entry.name.retain(|c| !c.is_control() && !turns(c));
        }
        Ok(listing)
    }

    /// Asks for files. They come as an offer with this key.
    pub async fn want(&self, connection: &Connection, wanted: Wanted) -> Said<()> {
        self.ask(connection, Question::Files(wanted))
            .await
            .map(drop)
    }

    /// Tells the other computer to do this.
    pub async fn order(&self, connection: &Connection, order: Order) -> Said<()> {
        let done = self.ask(connection, Question::Order(order.number())).await;
        done.map(drop).map_err(|reason| match reason.as_str() {
            UNKNOWN => "that computer has an older version of NEXUS".into(),
            _ => reason,
        })
    }

    /// Takes over a stream that began with one of `KINDS`.
    pub async fn arrived<G: Future<Output = Said<()>>>(
        &self,
        connection: &Connection,
        kind: u8,
        mut rx: RecvStream,
        answers: Answers<
            impl Fn() -> Said<()>,
            impl FnOnce(),
            impl FnOnce() -> Vec<(String, PathBuf)> + Send + 'static,
            impl FnOnce(Vec<PathBuf>, Vec<u8>) -> G,
            impl FnOnce(Order) -> Said<()>,
        >,
    ) -> Result<()> {
        let Answers {
            allowed,
            looked,
            start,
            give,
            obey,
        } = answers;
        if kind == TELLS {
            let mut id = vec![0; 16];
            timeout(STEP, rx.read_exact(&mut id)).await??;
            if let Some(waiting) = self.expected().remove(&id) {
                let _ = waiting.send(rx);
            }
            return Ok(());
        }
        let ask: Ask = timeout(STEP, read(&mut rx, LONGEST_QUESTION)).await??;
        if ask.id.len() != 16 {
            return Err(Error::other("unknown question").into());
        }
        let work = async {
            allowed()?;
            let Ok(turn) = self.0.looking.clone().try_acquire_owned() else {
                return Err("the other computer is still busy with earlier questions".into());
            };
            match ask.question {
                Some(Question::Folder(folder)) => {
                    looked();
                    // Disks make it wait.
                    let looking = tokio::task::spawn_blocking(move || {
                        // Kept until the disk answers, however long that takes.
                        let _turn = turn;
                        match folder.as_str() {
                            "" => Ok(beginning(start())),
                            folder => look(&absolute(folder)?),
                        }
                    });
                    looking.await.map_err(|error| error.to_string())?.map(Some)
                }
                Some(Question::Files(wanted)) => {
                    if wanted.key.len() != 16 || !(1..=MOST_WANTED).contains(&wanted.paths.len()) {
                        return Err("the other computer cannot send these at once".into());
                    }
                    let paths: Said<Vec<_>> =
                        wanted.paths.iter().map(|path| absolute(path)).collect();
                    give(paths?, wanted.key).await.map(|()| None)
                }
                Some(Question::Order(number)) => {
                    obey(Order::from_number(number).ok_or(UNKNOWN)?).map(|()| None)
                }
                None => Err(UNKNOWN.into()),
            }
        };
        let found = timeout(PATIENCE, work).await.unwrap_or_else(|_| {
            Err("it takes too long. macOS may be asking for permission on that screen".into())
        });
        let tell = match found {
            // It may not be allowed any more.
            Ok(listing) => match allowed() {
                Ok(()) => Tell {
                    failed: String::new(),
                    listing,
                },
                Err(failed) => Tell {
                    failed,
                    listing: None,
                },
            },
            Err(failed) => Tell {
                failed,
                listing: None,
            },
        };
        timeout(PATIENCE, say(connection, TELLS, &ask.id, &tell)).await?
    }
}

fn turns(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A path on a disk of this computer. A path on Windows can also name another computer, which
/// would then be told who the user here is.
fn absolute(path: &str) -> Said<PathBuf> {
    let path = PathBuf::from(path);
    let here = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), std::path::Prefix::Disk(_))
        }
        first => cfg!(not(windows)) && first == Some(Component::RootDir),
    };
    if here && path.is_absolute() {
        Ok(path)
    } else {
        Err("there is no such folder".into())
    }
}

fn beginning(start: Vec<(String, PathBuf)>) -> Listing {
    let entry = |(name, path): (String, PathBuf)| {
        Some(Entry {
            name,
            path: path.to_str()?.to_owned(),
            folder: true,
            size: 0,
            changed: 0,
        })
    };
    Listing {
        entries: start.into_iter().chain(disks()).filter_map(entry).collect(),
        ..Listing::default()
    }
}
#[cfg(windows)]
fn disks() -> Vec<(String, PathBuf)> {
    let disk = |letter| (format!("{letter}:"), PathBuf::from(format!("{letter}:\\")));
    let all = ('A'..='Z').map(disk);
    all.filter(|(_, path)| path.is_dir()).collect()
}
#[cfg(not(windows))]
fn disks() -> Vec<(String, PathBuf)> {
    let volumes = std::fs::read_dir("/Volumes").into_iter().flatten();
    let disk =
        |entry: std::fs::DirEntry| Some((entry.file_name().into_string().ok()?, entry.path()));
    let mut all: Vec<_> = volumes.flatten().filter_map(disk).collect();
    all.sort();
    all
}

#[cfg(windows)]
fn hidden(_: &str, about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    about.file_attributes() & HIDDEN != 0
}
#[cfg(not(windows))]
fn hidden(name: &str, _: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

/// Folders first, then files, by name. Leaves out what is hidden.
fn look(folder: &Path) -> Said<Listing> {
    let failed = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "that computer does not let NEXUS see this folder".to_owned()
        }
        std::io::ErrorKind::NotFound => "there is no such folder".to_owned(),
        _ => error.to_string(),
    };
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(failed)?.flatten() {
        // A name that is no text could not be asked for.
        let path = entry.path();
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // Follows links, and leaves out those that lead nowhere.
        let (Some(path), Ok(about)) = (path.to_str(), std::fs::metadata(&path)) else {
            continue;
        };
        if hidden(&name, &about) || !(about.is_dir() || about.is_file()) {
            continue;
        }
        let changed = about.modified().ok();
        let changed = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        entries.push(Entry {
            name,
            path: path.to_owned(),
            folder: about.is_dir(),
            size: if about.is_dir() { 0 } else { about.len() },
            changed: changed.map_or(0, |time| time.as_secs()),
        });
    }
    entries.sort_by_cached_key(|entry| (!entry.folder, entry.name.to_lowercase()));
    let more = entries.len() > MOST;
    entries.truncate(MOST);
    let name = |path: &Path| path.to_str().unwrap_or_default().to_owned();
    Ok(Listing {
        folder: name(folder),
        parent: folder.parent().map(name).unwrap_or_default(),
        entries,
        more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("nexus-browse-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(path.join("Trip")).unwrap();
            std::fs::write(path.join("b.txt"), b"hello").unwrap();
            std::fs::write(path.join("A.txt"), b"").unwrap();
            Self(path)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_shows_what_is_in_it() {
        let folder = Folder::new("look");
        #[cfg(unix)]
        {
            std::fs::write(folder.0.join(".secret"), b"x").unwrap();
            std::os::unix::fs::symlink("/nowhere", folder.0.join("broken")).unwrap();
            std::os::unix::fs::symlink(folder.0.join("Trip"), folder.0.join("Link")).unwrap();
        }
        let found = look(&folder.0).unwrap();
        let names: Vec<_> = found.entries.iter().map(|entry| &*entry.name).collect();
        #[cfg(unix)]
        assert_eq!(names, ["Link", "Trip", "A.txt", "b.txt"]);
        #[cfg(windows)]
        assert_eq!(names, ["Trip", "A.txt", "b.txt"]);
        let last = found.entries.last().unwrap();
        assert_eq!((last.size, last.folder), (5, false));
        assert!(last.changed > 1_600_000_000);
        assert_eq!(Path::new(&last.path), folder.0.join("b.txt"));
        assert_eq!(Path::new(&found.parent), folder.0.parent().unwrap());
        assert!(look(&folder.0.join("none"))
            .unwrap_err()
            .contains("no such"));
        assert!(look(&folder.0.join("b.txt")).is_err());
    }

    #[test]
    fn only_whole_paths_on_a_disk_here_are_looked_at() {
        let wrong = ["", "Documents", "../x", "./x", "\\\\server\\share\\x"];
        for path in wrong {
            assert!(absolute(path).is_err(), "{path}");
        }
        #[cfg(windows)]
        for path in [
            "\\x",
            "C:x",
            "/x",
            "\\\\?\\UNC\\server\\share",
            "\\\\.\\pipe\\x",
        ] {
            assert!(absolute(path).is_err(), "{path}");
        }
        let here = std::env::temp_dir();
        assert_eq!(absolute(here.to_str().unwrap()), Ok(here));
    }

    #[tokio::test]
    async fn another_computer_looks_and_asks_only_when_allowed() -> Result<()> {
        let folder = Folder::new("ask");
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { far_end.accept().await.unwrap().await };
        let (near, far) = tokio::join!(dialing, accepting);
        let (near, far) = (near?, far?);
        let open = Arc::new(AtomicBool::new(false));
        let given = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(Mutex::new(Vec::new()));
        let here = Browsing::default();
        for (connection, browsing) in [(near.clone(), here.clone()), (far, Browsing::default())] {
            let (open, given, did) = (open.clone(), given.clone(), done.clone());
            let start = folder.0.clone();
            tokio::spawn(async move {
                while let Ok(mut rx) = connection.accept_uni().await {
                    let mut kind = [0];
                    rx.read_exact(&mut kind).await.unwrap();
                    let allowed = || match open.load(Ordering::SeqCst) {
                        true => Ok(()),
                        false => Err("not\n allowed".to_owned()),
                    };
                    let start = start.clone();
                    let start = move || vec![("Home".to_owned(), start)];
                    let give = |paths, key| {
                        given.lock().unwrap().push((paths, key));
                        async { Ok(()) }
                    };
                    let obey = |what| {
                        did.lock().unwrap().push(what);
                        match what {
                            Order::Power(Power::Sleep) => Err("it cannot sleep".to_owned()),
                            _ => Ok(()),
                        }
                    };
                    let answers = Answers {
                        allowed,
                        looked: || {},
                        start,
                        give,
                        obey,
                    };
                    let done = browsing.arrived(&connection, kind[0], rx, answers);
                    done.await.unwrap();
                }
            });
        }
        let wanted = |paths: &[&str]| Wanted {
            key: vec![7; 16],
            paths: paths.iter().map(|path| path.to_string()).collect(),
        };
        let file = folder.0.join("b.txt");
        let file = file.to_str().unwrap();
        // The answer cannot break out of its line.
        assert_eq!(here.look(&near, "").await, Err("not allowed".into()));
        assert!(here.want(&near, wanted(&[file])).await.is_err());
        assert!(given.lock().unwrap().is_empty());
        assert!(here
            .order(&near, Order::Power(Power::Restart))
            .await
            .is_err());
        assert!(done.lock().unwrap().is_empty());

        open.store(true, Ordering::SeqCst);
        let first = here.look(&near, "").await.unwrap();
        assert_eq!((&*first.folder, &*first.parent), ("", ""));
        assert_eq!(first.entries[0].name, "Home");
        let inside = here.look(&near, &first.entries[0].path).await.unwrap();
        assert!(inside.entries.iter().any(|entry| entry.path == file));
        assert!(here.look(&near, "Trip").await.is_err());

        assert!(here.want(&near, wanted(&[])).await.is_err());
        assert!(here.want(&near, wanted(&[file, "b.txt"])).await.is_err());
        assert!(given.lock().unwrap().is_empty());
        here.want(&near, wanted(&[file])).await.unwrap();
        let expected = (vec![PathBuf::from(file)], vec![7; 16]);
        assert_eq!(*given.lock().unwrap(), [expected]);
        for order in Order::ALL {
            let expected = match order {
                Order::Power(Power::Sleep) => Err("it cannot sleep".into()),
                _ => Ok(()),
            };
            assert_eq!(here.order(&near, order).await, expected);
        }
        assert_eq!(*done.lock().unwrap(), Order::ALL);
        for odd in [0, 6] {
            let odd = here.ask(&near, Question::Order(odd)).await;
            assert_eq!(odd, Err(UNKNOWN.into()));
        }
        assert!(here.expected().is_empty());

        near.close(0u32.into(), b"");
        assert_eq!(here.look(&near, "").await, Err(lost("")));
        Ok(())
    }
}
