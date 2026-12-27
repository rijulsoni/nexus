//! Looking through the folders of another computer, over a session, and asking for files from
//! there, or to lock, sleep, restart or hide its screen, and writing to whoever is there. Whether
//! that is allowed is up to the computer that is asked. The files then come as
//! an offer (`transfer`) with the key that the question named, so nobody has to agree again.
use super::{Error, Result};
use nexus_core::{
    change::{hidden, on_a_disk as absolute},
    Power,
};
use prost::{Message, Oneof};
use quinn::{Connection, RecvStream};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, UNIX_EPOCH},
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
/// How long a search goes on, so that its answer comes in time, and how much it finds.
const SEARCH: Duration = Duration::from_secs(20);
pub const MOST_FOUND: usize = 200;
/// How long a message or what is searched for may be, in characters.
pub const LONGEST_MESSAGE: usize = 4_000;
const LONGEST_SEARCH: usize = 200;
const MOST_PROGRAMS: usize = 500;

#[derive(Clone, PartialEq, Message)]
struct Ask {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(oneof = "Question", tags = "2, 3, 4, 5, 6, 7, 8, 9, 10, 11")]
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
    #[prost(message, tag = "5")]
    Search(Sought),
    /// For whoever is there.
    #[prost(string, tag = "6")]
    Message(String),
    /// Files that will be offered with a key belong into this folder.
    #[prost(message, tag = "7")]
    Place(Place),
    /// What a file looks like inside.
    #[prost(string, tag = "8")]
    Peek(String),
    #[prost(message, tag = "9")]
    Change(Edit),
    /// How busy it is. Always true.
    #[prost(bool, tag = "10")]
    Health(bool),
    /// Which programs are open, or to close one.
    #[prost(message, tag = "11")]
    Programs(Close),
}
/// The program that should close. Without a number, none.
#[derive(Clone, PartialEq, Message)]
pub struct Close {
    #[prost(uint32, tag = "1")]
    pub id: u32,
    /// Has to fit, because another program may have that number by now.
    #[prost(string, tag = "2")]
    pub name: String,
    /// At once, without asking about unsaved work.
    #[prost(bool, tag = "3")]
    pub force: bool,
}
/// A program that is open, and what it takes with its helpers.
#[derive(Clone, PartialEq, Message)]
pub struct Program {
    #[prost(uint32, tag = "1")]
    pub id: u32,
    #[prost(string, tag = "2")]
    pub name: String,
    /// In percent, of all processors.
    #[prost(uint32, tag = "3")]
    pub processor: u32,
    /// In bytes.
    #[prost(uint64, tag = "4")]
    pub memory: u64,
    /// It does not answer the system there. A Mac does not say so.
    #[prost(bool, tag = "5")]
    pub stuck: bool,
}
#[derive(Clone, PartialEq, Message)]
struct Edit {
    /// 1 for a new folder in the one named, 2 for another name, 3 for the Trash.
    #[prost(uint32, tag = "1")]
    what: u32,
    #[prost(string, repeated, tag = "2")]
    paths: Vec<String>,
    /// The new one.
    #[prost(string, tag = "3")]
    name: String,
}
/// Something to be done with files over there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    New { within: PathBuf, name: String },
    Rename { path: PathBuf, name: String },
    Trash(Vec<PathBuf>),
}
impl Change {
    fn read(edit: Edit) -> Said<Self> {
        let paths: Said<Vec<_>> = edit.paths.iter().map(|path| absolute(path)).collect();
        let (mut paths, name) = (paths?, edit.name);
        if !(1..=MOST_WANTED).contains(&paths.len()) {
            return Err("this is not possible at once".into());
        }
        match (edit.what, paths.len()) {
            (1, 1) => Ok(Self::New {
                within: paths.remove(0),
                name,
            }),
            (2, 1) => Ok(Self::Rename {
                path: paths.remove(0),
                name,
            }),
            (3, _) => Ok(Self::Trash(paths)),
            _ => Err(UNKNOWN.into()),
        }
    }
}
/// What a file looks like inside: how its text begins, or a small picture.
#[derive(Clone, PartialEq, Message)]
pub struct Peek {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(uint32, tag = "2")]
    pub width: u32,
    #[prost(uint32, tag = "3")]
    pub height: u32,
    /// Red, green, blue and 255 for each pixel. Empty if there is no picture.
    #[prost(bytes = "vec", tag = "4")]
    pub pixels: Vec<u8>,
}
impl Peek {
    /// It comes from another computer.
    fn is_good(&self) -> bool {
        let most = 1024;
        let size = u64::from(self.width) * u64::from(self.height) * 4;
        (self.width == 0) == (self.height == 0)
            && self.width <= most
            && self.height <= most
            && self.pixels.len() as u64 == size
    }
}
/// How busy a computer is, in bytes apart from the first. What it does not know is 0.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Health {
    /// In percent, of all its processors.
    #[prost(uint32, tag = "1")]
    pub processor: u32,
    #[prost(uint64, tag = "2")]
    pub memory_used: u64,
    #[prost(uint64, tag = "3")]
    pub memory: u64,
    #[prost(uint64, tag = "4")]
    pub disk_free: u64,
    #[prost(uint64, tag = "5")]
    pub disk: u64,
}
/// Files and folders whose names have all these words, in any order.
#[derive(Clone, PartialEq, Message)]
struct Sought {
    /// Where to look, with all that is inside. Without it, where one begins.
    #[prost(string, tag = "1")]
    folder: String,
    #[prost(string, tag = "2")]
    words: String,
}
#[derive(Clone, PartialEq, Message)]
struct Place {
    #[prost(bytes = "vec", tag = "1")]
    key: Vec<u8>,
    #[prost(string, tag = "2")]
    folder: String,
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
        Ok(Self {
            key: new_key()?,
            paths,
        })
    }
}
/// For files that both sides have to recognise.
pub fn new_key() -> Said<Vec<u8>> {
    let mut key = vec![0; 16];
    getrandom::fill(&mut key).map_err(|error| error.to_string())?;
    Ok(key)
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
impl Entry {
    /// Absent if the path is no text, because then nobody could ask for it.
    fn new(name: String, path: &Path, about: &std::fs::Metadata) -> Option<Self> {
        let changed = about.modified().ok();
        let changed = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        Some(Self {
            name,
            path: path.to_str()?.to_owned(),
            folder: about.is_dir(),
            size: if about.is_dir() { 0 } else { about.len() },
            changed: changed.map_or(0, |time| time.as_secs()),
        })
    }
}
#[derive(Clone, PartialEq, Message)]
struct Tell {
    /// Why not. Empty if all is well.
    #[prost(string, tag = "1")]
    failed: String,
    /// Empty when files were asked for.
    #[prost(message, optional, tag = "2")]
    listing: Option<Listing>,
    #[prost(message, optional, tag = "3")]
    peek: Option<Peek>,
    #[prost(message, optional, tag = "4")]
    health: Option<Health>,
    #[prost(message, repeated, tag = "5")]
    programs: Vec<Program>,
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
pub struct Answers<A, L, S, G, F, K, C, P, M, H, O> {
    /// Says why the other computer may not ask.
    pub allowed: A,
    /// It looks into a folder now.
    pub looked: L,
    /// Where it can begin to look.
    pub start: S,
    /// Offers it the files that it wants.
    pub give: G,
    /// Files with this key belong into this folder, which exists.
    pub place: F,
    /// What this file looks like inside. It may take a moment, as the next one may.
    pub peek: K,
    pub change: C,
    pub obey: P,
    /// Shows a message. It decides itself who may write.
    pub message: M,
    /// How busy this computer is. It decides itself who may know, and may take a moment.
    pub health: H,
    /// Which programs are open, or none after one was told to close. It may take a moment.
    pub programs: O,
}
/// What someone wrote, as it can be shown. Nothing if nothing is left of it.
fn readable(text: &str) -> Option<String> {
    let shown = |c: &char| (!c.is_control() || *c == '\n') && !turns(*c);
    let text: String = text.chars().filter(shown).take(LONGEST_MESSAGE).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
const OLD: &str = "that computer has an older version of NEXUS";
/// The page of the app explains what to do when it sees this.
pub const NOT_ALLOWED: &str = "not allowed there";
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
        let told = self.ask_all(connection, question).await;
        told.map(|tell| tell.listing.unwrap_or_default())
    }
    async fn ask_all(&self, connection: &Connection, question: Question) -> Said<Tell> {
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
                return Ok(tell);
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
        let question = Question::Folder(folder.into());
        self.ask(connection, question).await.map(tidy)
    }

    /// Files and folders over there with these words in their names, in `folder` or, if that is
    /// empty, wherever one begins. `more` if that may not be all.
    pub async fn search(
        &self,
        connection: &Connection,
        folder: &str,
        words: &str,
    ) -> Said<Listing> {
        let question = Question::Search(Sought {
            folder: folder.into(),
            words: words.chars().take(LONGEST_SEARCH).collect(),
        });
        let found = self.ask(connection, question).await;
        found.map(tidy).map_err(newer)
    }

    /// Writes to whoever is at the other computer. Returns the text as it is shown there.
    pub async fn write(&self, connection: &Connection, text: &str) -> Said<String> {
        if text.chars().count() > LONGEST_MESSAGE {
            return Err("this is too long for a message".into());
        }
        let text = readable(text).ok_or("write something first")?;
        let written = self.ask(connection, Question::Message(text.clone())).await;
        // Earlier versions say no to all questions unless they expect this computer.
        written.map(|_| text).map_err(|reason| match &*reason {
            NOT_ALLOWED => OLD.into(),
            _ => newer(reason),
        })
    }

    /// How busy the other computer is.
    pub async fn health(&self, connection: &Connection) -> Said<Health> {
        let told = self.ask_all(connection, Question::Health(true)).await;
        // As with messages, earlier versions may just say no.
        let told = told.map_err(|reason| match &*reason {
            NOT_ALLOWED => OLD.into(),
            _ => newer(reason),
        })?;
        let mut health = told.health.ok_or("that computer did not say")?;
        health.processor = health.processor.min(100);
        health.memory_used = health.memory_used.min(health.memory);
        health.disk_free = health.disk_free.min(health.disk);
        Ok(health)
    }

    /// Which programs are open over there.
    pub async fn programs(&self, connection: &Connection) -> Said<Vec<Program>> {
        let question = Question::Programs(Close::default());
        let told = self.ask_all(connection, question).await.map_err(newer)?;
        let mut all = told.programs;
        all.truncate(MOST_PROGRAMS);
        for one in &mut all {
            one.processor = one.processor.min(100);
            one.name.retain(|c| !c.is_control() && !turns(c));
        }
        Ok(all)
    }
    /// Asks a program over there to close, or ends it at once.
    pub async fn close(&self, connection: &Connection, close: Close) -> Said<()> {
        if close.id == 0 {
            return Err("that program is not open any more".into());
        }
        let done = self.ask(connection, Question::Programs(close)).await;
        done.map(drop).map_err(newer)
    }

    /// Asks for files. They come as an offer with this key.
    pub async fn want(&self, connection: &Connection, wanted: Wanted) -> Said<()> {
        self.ask(connection, Question::Files(wanted))
            .await
            .map(drop)
    }

    /// Says that the files which are offered next with this key belong into this folder.
    pub async fn place(&self, connection: &Connection, folder: &str, key: Vec<u8>) -> Said<()> {
        let place = Place {
            key,
            folder: folder.into(),
        };
        let placed = self.ask(connection, Question::Place(place)).await;
        placed.map(drop).map_err(newer)
    }

    /// What a file over there looks like inside.
    pub async fn peek(&self, connection: &Connection, path: &str) -> Said<Peek> {
        let told = self.ask_all(connection, Question::Peek(path.into())).await;
        let peek = told.map_err(newer)?.peek.unwrap_or_default();
        if !peek.is_good() {
            return Err("that computer sent no picture".into());
        }
        Ok(peek)
    }

    /// Makes a folder within another one over there.
    pub async fn new_folder(&self, connection: &Connection, within: &str, name: &str) -> Said<()> {
        self.edit(connection, 1, vec![within.into()], name).await
    }
    pub async fn rename(&self, connection: &Connection, path: &str, name: &str) -> Said<()> {
        self.edit(connection, 2, vec![path.into()], name).await
    }
    /// Puts files and folders into the Trash over there.
    pub async fn trash(&self, connection: &Connection, paths: Vec<String>) -> Said<()> {
        self.edit(connection, 3, paths, "").await
    }
    async fn edit(
        &self,
        connection: &Connection,
        what: u32,
        paths: Vec<String>,
        name: &str,
    ) -> Said<()> {
        let name = name.into();
        let question = Question::Change(Edit { what, paths, name });
        let done = self.ask(connection, question).await;
        done.map(drop).map_err(newer)
    }

    /// Tells the other computer to do this.
    pub async fn order(&self, connection: &Connection, order: Order) -> Said<()> {
        let done = self.ask(connection, Question::Order(order.number())).await;
        done.map(drop).map_err(newer)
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
            impl FnOnce(PathBuf, Vec<u8>),
            impl FnOnce(PathBuf) -> Said<Peek> + Send + 'static,
            impl FnOnce(Change) -> Said<()> + Send + 'static,
            impl FnOnce(Order) -> Said<()>,
            impl FnOnce(String) -> Said<()>,
            impl FnOnce() -> Said<Health> + Send + 'static,
            impl FnOnce(Option<Close>) -> Said<Vec<Program>> + Send + 'static,
        >,
    ) -> Result<()> {
        let Answers {
            allowed,
            looked,
            start,
            give,
            place,
            peek,
            change,
            obey,
            message,
            health,
            programs,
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
        if let Some(Question::Message(text)) = ask.question {
            let taken = readable(&text).ok_or_else(|| "there is no text in it".to_owned());
            let failed = taken.and_then(message).err().unwrap_or_default();
            let tell = Tell {
                failed,
                ..Tell::default()
            };
            return timeout(PATIENCE, say(connection, TELLS, &ask.id, &tell)).await?;
        }
        if let Some(Question::Health(_)) = ask.question {
            let turn = self.0.looking.clone().try_acquire_owned();
            let found = match turn {
                Ok(turn) => {
                    let looking = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        health()
                    });
                    looking.await.unwrap_or_else(|error| Err(error.to_string()))
                }
                Err(_) => Err("the other computer is still busy with earlier questions".into()),
            };
            let tell = Tell {
                health: found.as_ref().ok().copied(),
                failed: found.err().unwrap_or_default(),
                ..Tell::default()
            };
            return timeout(PATIENCE, say(connection, TELLS, &ask.id, &tell)).await?;
        }
        let mut seen = None;
        let mut running = Vec::new();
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
                        let folder = match folder.as_str() {
                            "" => None,
                            folder => Some(absolute(folder)?),
                        };
                        look_here(folder.as_deref(), start)
                    });
                    looking.await.map_err(|error| error.to_string())?.map(Some)
                }
                Some(Question::Search(sought)) => {
                    looked();
                    let searching = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        let folder = match sought.folder.as_str() {
                            "" => None,
                            folder => Some(absolute(folder)?),
                        };
                        search_here(folder.as_deref(), &sought.words, start, || false)
                    });
                    let found = searching.await.map_err(|error| error.to_string())?;
                    found.map(Some)
                }
                Some(Question::Files(wanted)) => {
                    if wanted.key.len() != 16 || !(1..=MOST_WANTED).contains(&wanted.paths.len()) {
                        return Err("the other computer cannot send these at once".into());
                    }
                    let paths: Said<Vec<_>> =
                        wanted.paths.iter().map(|path| absolute(path)).collect();
                    give(paths?, wanted.key).await.map(|()| None)
                }
                Some(Question::Place(wanted)) => {
                    if wanted.key.len() != 16 {
                        return Err(UNKNOWN.into());
                    }
                    let folder = absolute(&wanted.folder)?;
                    let there = folder.clone();
                    let looking = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        there.is_dir()
                    });
                    if !looking.await.map_err(|error| error.to_string())? {
                        return Err("there is no such folder".into());
                    }
                    place(folder, wanted.key);
                    Ok(None)
                }
                Some(Question::Peek(path)) => {
                    looked();
                    let path = absolute(&path)?;
                    let looking = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        peek(path)
                    });
                    seen = Some(looking.await.map_err(|error| error.to_string())??);
                    Ok(None)
                }
                Some(Question::Change(edit)) => {
                    let wanted = Change::read(edit)?;
                    let working = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        change(wanted)
                    });
                    working.await.map_err(|error| error.to_string())??;
                    Ok(None)
                }
                Some(Question::Programs(close)) => {
                    let working = tokio::task::spawn_blocking(move || {
                        let _turn = turn;
                        programs((close.id != 0).then_some(close))
                    });
                    running = working.await.map_err(|error| error.to_string())??;
                    Ok(None)
                }
                Some(Question::Order(number)) => {
                    obey(Order::from_number(number).ok_or(UNKNOWN)?).map(|()| None)
                }
                Some(Question::Message(_) | Question::Health(_)) | None => Err(UNKNOWN.into()),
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
                    peek: seen,
                    health: None,
                    programs: running,
                },
                Err(failed) => Tell {
                    failed,
                    ..Tell::default()
                },
            },
            Err(failed) => Tell {
                failed,
                ..Tell::default()
            },
        };
        timeout(PATIENCE, say(connection, TELLS, &ask.id, &tell)).await?
    }
}

/// What an earlier version says to a question that it does not know.
fn newer(reason: String) -> String {
    match reason.as_str() {
        UNKNOWN => OLD.into(),
        _ => reason,
    }
}
/// Names are only shown. Some characters turn the text around them.
fn tidy(mut listing: Listing) -> Listing {
    listing.entries.truncate(MOST);
    for entry in &mut listing.entries {
        entry.name.retain(|c| !c.is_control() && !turns(c));
    }
    listing
}

fn turns(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// What is in a folder here, or where to begin. Disks make it wait.
pub fn look_here(
    folder: Option<&Path>,
    start: impl FnOnce() -> Vec<(String, PathBuf)>,
) -> Said<Listing> {
    match folder {
        None => Ok(beginning(start())),
        Some(folder) => look(folder),
    }
}

/// Files and folders here with these words in their names, in a folder or wherever one begins. It
/// ends early once `stopped`.
pub fn search_here(
    folder: Option<&Path>,
    words: &str,
    start: impl FnOnce() -> Vec<(String, PathBuf)>,
    stopped: impl Fn() -> bool,
) -> Said<Listing> {
    let from = match folder {
        None => start().into_iter().map(|(_, path)| path).collect(),
        Some(folder) => vec![folder.to_owned()],
    };
    let until = Instant::now() + SEARCH;
    search(from, words, || stopped() || Instant::now() > until)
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

/// Whether a search goes into this folder. Not where programs keep their things, which on a Mac
/// would also make it ask about contacts, photos and more.
fn searched(name: &str, about: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const HIDDEN: u32 = 0x8000;
        if about.st_flags() & HIDDEN != 0 {
            return false;
        }
    }
    let kind = Path::new(name)
        .extension()
        .and_then(|kind| kind.to_str())
        .unwrap_or_default();
    let whole = ["app", "photoslibrary", "musiclibrary", "tvlibrary"];
    about.is_dir() && !(cfg!(target_os = "macos") && whole.contains(&kind))
}

/// What has all the words in its name, in these folders and all inside, the nearest first. Follows
/// no links, and leaves out what is hidden and what cannot be read.
fn search(from: Vec<PathBuf>, words: &str, over: impl Fn() -> bool) -> Said<Listing> {
    let words = words.to_lowercase();
    let words: Vec<_> = words.split_whitespace().collect();
    if words.is_empty() {
        return Err("write what to look for".into());
    }
    // Home has most of the others in it.
    let mut inside: Vec<_> = Vec::new();
    for path in &from {
        let covered = from
            .iter()
            .any(|other| other != path && path.starts_with(other));
        if !covered && !inside.contains(path) {
            inside.push(path.clone());
        }
    }
    let mut next = VecDeque::from(inside);
    let mut found = Listing::default();
    while let Some(folder) = next.pop_front() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if found.entries.len() == MOST_FOUND || over() {
                found.more = true;
                return Ok(found);
            }
            let path = entry.path();
            // Of a link itself, which is then neither.
            let (Ok(name), Ok(about)) = (entry.file_name().into_string(), entry.metadata()) else {
                continue;
            };
            if hidden(&name, &about) || !(about.is_dir() || about.is_file()) {
                continue;
            }
            if searched(&name, &about) {
                next.push_back(path.clone());
            }
            let lower = name.to_lowercase();
            if words.iter().all(|word| lower.contains(word)) {
                found.entries.extend(Entry::new(name, &path, &about));
            }
        }
    }
    Ok(found)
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
        let Ok(about) = std::fs::metadata(&path) else {
            continue;
        };
        if hidden(&name, &about) || !(about.is_dir() || about.is_file()) {
            continue;
        }
        entries.extend(Entry::new(name, &path, &about));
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
    fn a_search_goes_deep_but_not_everywhere() {
        let folder = Folder::new("search");
        let deep = folder.0.join("Trip/Bills 2026/May");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("Electric bill.PDF"), b"x").unwrap();
        #[cfg(unix)]
        {
            let hidden = folder.0.join(".old");
            std::fs::create_dir(&hidden).unwrap();
            std::fs::write(hidden.join("bill.pdf"), b"x").unwrap();
            // Round and round, if links were followed.
            std::os::unix::fs::symlink(&folder.0, folder.0.join("Trip/bill")).unwrap();
        }
        let names = |from: Vec<PathBuf>, words: &str| {
            let found = search(from, words, || false).unwrap();
            assert!(!found.more);
            let names = found.entries.into_iter().map(|entry| entry.name);
            names.collect::<Vec<_>>()
        };
        let all = vec![folder.0.join("Trip"), folder.0.clone()];
        assert_eq!(names(all, "bill"), ["Bills 2026", "Electric bill.PDF"]);
        assert_eq!(names(vec![deep], "pdf bill"), ["Electric bill.PDF"]);
        assert!(names(vec![folder.0.join("none")], "bill").is_empty());

        for number in 0..=MOST_FOUND {
            std::fs::write(folder.0.join(format!("same {number}")), b"").unwrap();
        }
        let found = search(vec![folder.0.clone()], "same", || false).unwrap();
        assert!(found.more && found.entries.len() == MOST_FOUND);
        let late = search(vec![folder.0.clone()], "same", || true).unwrap();
        assert!(late.more && late.entries.is_empty());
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
        let written = Arc::new(Mutex::new(Vec::new()));
        let placed = Arc::new(Mutex::new(Vec::new()));
        let edited = Arc::new(Mutex::new(Vec::new()));
        let here = Browsing::default();
        for (connection, browsing) in [(near.clone(), here.clone()), (far, Browsing::default())] {
            let (open, given, did) = (open.clone(), given.clone(), done.clone());
            let start = folder.0.clone();
            let (texts, places) = (written.clone(), placed.clone());
            let edits = edited.clone();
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
                    let message = |text| {
                        texts.lock().unwrap().push(text);
                        Ok(())
                    };
                    let answers = Answers {
                        allowed,
                        looked: || {},
                        start,
                        give,
                        place: |folder, key| places.lock().unwrap().push((folder, key)),
                        peek: |path: PathBuf| {
                            let odd = path.ends_with("A.txt");
                            Ok(Peek {
                                text: "hello".into(),
                                width: if odd { 9 } else { 0 },
                                ..Peek::default()
                            })
                        },
                        change: {
                            let edits = edits.clone();
                            move |change| {
                                edits.lock().unwrap().push(change);
                                Ok(())
                            }
                        },
                        obey,
                        message,
                        health: || {
                            Ok(Health {
                                processor: 140,
                                memory_used: 3,
                                memory: 8,
                                ..Health::default()
                            })
                        },
                        programs: |close: Option<Close>| match close {
                            None => Ok(vec![Program {
                                id: 7,
                                name: "Notes".into(),
                                processor: 300,
                                ..Program::default()
                            }]),
                            Some(close) if close.id == 7 && close.name == "Notes" => Ok(Vec::new()),
                            Some(_) => Err("that program is not open any more".into()),
                        },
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

        assert!(here.peek(&near, file).await.is_err());
        assert!(here.trash(&near, vec![file.into()]).await.is_err());
        assert!(edited.lock().unwrap().is_empty());
        let inbox = folder.0.join("Trip");
        let inbox = inbox.to_str().unwrap();
        assert!(here.place(&near, inbox, vec![8; 16]).await.is_err());
        assert!(placed.lock().unwrap().is_empty());
        assert!(here.search(&near, "", "b").await.is_err());
        // Writing is no question about this computer, so it has its own rules.
        let text = here.write(&near, " two\n\u{202e}lines\u{7} ").await;
        assert_eq!(text.as_deref(), Ok("two\nlines"));
        assert_eq!(*written.lock().unwrap(), ["two\nlines"]);
        assert!(here.write(&near, " \u{7}\n").await.is_err());
        // Neither is how busy it is, and nonsense is put right.
        let health = here.health(&near).await.unwrap();
        assert_eq!((health.processor, health.memory_used), (100, 3));
        let end = |id, name: &str| Close {
            id,
            name: name.into(),
            force: false,
        };
        assert!(here.programs(&near).await.is_err());
        assert!(here.close(&near, end(7, "Notes")).await.is_err());
        let long = "x".repeat(LONGEST_MESSAGE + 1);
        assert!(here.write(&near, &long).await.is_err());
        assert_eq!(written.lock().unwrap().len(), 1);

        open.store(true, Ordering::SeqCst);
        let programs = here.programs(&near).await.unwrap();
        assert_eq!((&*programs[0].name, programs[0].processor), ("Notes", 100));
        here.close(&near, end(7, "Notes")).await.unwrap();
        for wrong in [end(7, "Mail"), end(0, "Notes")] {
            assert!(here.close(&near, wrong).await.is_err());
        }
        let found = here.search(&near, "", " TXT b").await.unwrap();
        assert_eq!(found.entries.len(), 1);
        assert_eq!(
            found.entries[0].path,
            folder.0.join("b.txt").to_str().unwrap()
        );
        assert!(here.search(&near, "Trip", "b").await.is_err());
        assert!(here.search(&near, "", " ").await.is_err());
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
        assert_eq!(here.peek(&near, file).await.unwrap().text, "hello");
        // A picture that is not as large as it says.
        let odd = folder.0.join("A.txt");
        assert!(here.peek(&near, odd.to_str().unwrap()).await.is_err());
        assert!(here.peek(&near, "b.txt").await.is_err());
        here.new_folder(&near, inbox, "Bills").await.unwrap();
        here.rename(&near, file, "c.txt").await.unwrap();
        here.trash(&near, vec![file.into()]).await.unwrap();
        assert!(here.trash(&near, Vec::new()).await.is_err());
        assert!(here.trash(&near, vec!["b.txt".into()]).await.is_err());
        let expected = [
            Change::New {
                within: inbox.into(),
                name: "Bills".into(),
            },
            Change::Rename {
                path: file.into(),
                name: "c.txt".into(),
            },
            Change::Trash(vec![file.into()]),
        ];
        assert_eq!(*edited.lock().unwrap(), expected);
        // Only a folder that is there, by its whole name.
        for wrong in ["Trip", file, "", &format!("{inbox}/none")] {
            assert!(here.place(&near, wrong, vec![8; 16]).await.is_err());
        }
        assert!(here.place(&near, inbox, vec![8; 3]).await.is_err());
        assert!(placed.lock().unwrap().is_empty());
        here.place(&near, inbox, vec![8; 16]).await.unwrap();
        let expected = (PathBuf::from(inbox), vec![8; 16]);
        assert_eq!(*placed.lock().unwrap(), [expected]);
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
