//! Files between computers, over a session. The sender opens a stream with an offer, and the
//! other side answers on a stream of its own: whether it wants them, how much it has written and
//! how it ended. Each file is followed by its SHA-256, and gets its name only once that is right.
//! When the connection breaks, the receiver keeps what it has for a while, and an offer with the
//! same key goes on from there over the next connection.
use super::{Error, Result};
use nexus_core::files::{fresh_folder, safe_name, Incoming};
use prost::{Message, Oneof};
use quinn::{Connection, RecvStream, SendStream};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    future::{pending, Future},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot, watch, Notify},
    time::{sleep, timeout},
};

const FILES: u8 = b'F';
const ANSWERS: u8 = b'A';
/// How the streams begin that belong here.
pub const KINDS: [u8; 2] = [FILES, ANSWERS];

const MOST: usize = 10_000;
/// How many folders a file may be in.
const DEEPEST: usize = 32;
/// Why files did not arrive when someone ended it here or over there.
pub const STOPPED: &str = "stopped";
pub const STOPPED_THERE: &str = "the other computer stopped";
const LARGEST: u64 = 64 * 1024 * 1024 * 1024;
/// The most that a copy brings along, in all. Nobody asked for it to be sent, so it stays small.
pub const LARGEST_COPY: u64 = 100 * 1024 * 1024;
const LONGEST_NAME: usize = 200;
const LONGEST_OFFER: usize = 4 * 1024 * 1024;
const LONGEST_ANSWER: usize = 4 * 1024;
const PIECE: usize = 64 * 1024;
/// How much may be on its way to the disk over there.
const AHEAD: u64 = 2 * 1024 * 1024;
/// The same while the keyboard or the screen goes over this connection too, and how many bytes a
/// second then.
const AHEAD_BUSY: u64 = 2 * PIECE as u64;
const PACE_BUSY: f64 = 3e6;
const SILENCE: Duration = Duration::from_secs(10);
const DECISION: Duration = Duration::from_secs(60);
/// How long both sides wait for the connection to come back.
pub const PATIENCE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, PartialEq, Message)]
struct Offer {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(message, repeated, tag = "2")]
    files: Vec<Item>,
    /// Copied over there, for the clipboard here. An older version takes it for a usual offer.
    #[prost(bool, tag = "3")]
    copied: bool,
    /// Stays the same when the files are offered once more. Without it nothing is kept.
    #[prost(bytes = "vec", tag = "4")]
    key: Vec<u8>,
    /// The connection broke on the way, after the other side had agreed.
    #[prost(bool, tag = "5")]
    again: bool,
}
/// How far the receiver is: whole files with their hashes, and bytes of the next one.
#[derive(Clone, Copy, PartialEq, Message)]
struct Place {
    #[prost(uint32, tag = "1")]
    files: u32,
    #[prost(uint64, tag = "2")]
    bytes: u64,
}
impl Place {
    fn fits(self, files: &[Item]) -> bool {
        let next = files.get(self.files as usize).map_or(0, |file| file.size);
        self.files as usize <= files.len() && self.bytes <= next
    }
    fn total(self, files: &[Item]) -> u64 {
        total(&files[..self.files as usize]) + self.bytes
    }
}
/// A file that is offered.
#[derive(Clone, PartialEq, Message)]
pub struct Item {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    /// The folders it is in, the outermost first. None for a file that was chosen itself.
    #[prost(string, repeated, tag = "3")]
    pub folders: Vec<String>,
}

#[derive(Clone, PartialEq, Message)]
struct Wire {
    #[prost(oneof = "Answer", tags = "1, 2, 3, 4, 5, 6")]
    answer: Option<Answer>,
}
#[derive(Clone, PartialEq, Oneof)]
enum Answer {
    /// The offer arrived, and the user is asked.
    #[prost(bool, tag = "1")]
    Asking(bool),
    #[prost(bool, tag = "2")]
    Accepted(bool),
    /// Bytes of all files that are written.
    #[prost(uint64, tag = "3")]
    Taken(u64),
    #[prost(bool, tag = "4")]
    Saved(bool),
    /// Why it ended early.
    #[prost(string, tag = "5")]
    Failed(String),
    /// Where to go on. Comes before `Accepted`, only for files that are offered again.
    #[prost(message, tag = "6")]
    From(Place),
}

/// How far it is, for showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub name: String,
    pub percent: u8,
    /// How many more files follow.
    pub waiting: usize,
}
fn total(files: &[Item]) -> u64 {
    files
        .iter()
        .fold(0, |sum, file| sum.saturating_add(file.size))
}
fn progress(files: &[Item], done: u64) -> Progress {
    let total = total(files);
    let mut before = 0;
    let at = files.iter().position(|file| {
        before += file.size;
        done < before
    });
    let at = at.unwrap_or(files.len() - 1);
    Progress {
        name: files[at].name.clone(),
        percent: (u128::from(done) * 100 / u128::from(total.max(1))).min(100) as u8,
        waiting: files.len() - 1 - at,
    }
}

async fn write(tx: &mut SendStream, message: &impl Message) -> Result<()> {
    let body = message.encode_to_vec();
    tx.write_all(&(body.len() as u32).to_be_bytes()).await?;
    Ok(tx.write_all(&body).await?)
}
async fn read<M: Message + Default>(rx: &mut RecvStream, longest: usize) -> Result<M> {
    let mut size = [0; 4];
    rx.read_exact(&mut size).await?;
    let size = u32::from_be_bytes(size) as usize;
    if size > longest {
        return Err(Error::other("the message is too long").into());
    }
    let mut body = vec![0; size];
    rx.read_exact(&mut body).await?;
    Ok(M::decode(body.as_slice())?)
}

type Said<T> = std::result::Result<T, String>;
fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}
fn lost(_: impl std::fmt::Display) -> String {
    "the connection ended".into()
}

/// Offers that wait for their answers, by number.
type Expected = HashMap<Vec<u8>, oneshot::Sender<RecvStream>>;

/// Brings answers to the offers they belong to. One for all connections.
#[derive(Clone, Default)]
pub struct Transfers(Arc<Shared>);
#[derive(Default)]
struct Shared {
    expected: Mutex<Expected>,
    /// By key, what arrives now and what waits for its connection.
    arriving: Mutex<HashMap<Vec<u8>, Arriving>>,
}
enum Arriving {
    /// Told when the same files are offered again, so the old connection is dead.
    Now(Arc<Notify>),
    Waits(Kept, Instant),
    /// All was saved, but the sender may not know.
    Done(Vec<Item>, Instant),
}
struct Kept {
    files: Vec<Item>,
    work: Work,
}
/// The thread that writes, as seen from the connection. It ends when this is dropped.
struct Work {
    give: mpsc::Sender<Part>,
    reports: mpsc::UnboundedReceiver<Said<Report>>,
    saved: Vec<PathBuf>,
    /// What was given to the thread.
    place: Place,
}

/// Files to be sent, over as many connections as it takes.
#[derive(Clone)]
pub struct Parcel {
    paths: Vec<PathBuf>,
    copied: bool,
    key: Vec<u8>,
    found: Option<Vec<(PathBuf, Item)>>,
    begun: bool,
}
impl Parcel {
    /// `copied` files are for the clipboard over there. They do not go on after a break.
    pub fn new(paths: Vec<PathBuf>, copied: bool) -> Self {
        Self {
            paths,
            copied,
            key: Vec::new(),
            found: None,
            begun: false,
        }
    }
    /// Files that the other computer has asked for with this key, by which it knows them.
    pub fn wanted(paths: Vec<PathBuf>, key: Vec<u8>) -> Self {
        Self {
            key,
            ..Self::new(paths, false)
        }
    }
    /// Finds the files, also those in folders. `send` does so too if nobody has.
    pub async fn find(&mut self) -> Said<()> {
        if self.found.is_none() {
            let paths = self.paths.clone();
            // Large folders take a while.
            let looking = tokio::task::spawn_blocking(move || look(&paths));
            self.found = Some(looking.await.map_err(text)??);
        }
        Ok(())
    }
    /// Whether another connection can carry the rest.
    pub fn can_go_on(&self) -> bool {
        self.begun && !self.copied
    }
}

/// An offer from another computer.
pub struct Offered {
    connection: Connection,
    id: Vec<u8>,
    /// With names that are safe to show and to use.
    pub files: Vec<Item>,
    /// For the clipboard, and then not more than `LARGEST_COPY`.
    pub copied: bool,
    /// The same when they are offered again.
    pub key: Vec<u8>,
    /// Someone here agreed before, and the connection broke.
    pub again: bool,
    transfers: Transfers,
    rx: RecvStream,
}

/// Find the files the user chose, also those in folders. Fails before anything is offered.
fn look(paths: &[PathBuf]) -> Said<Vec<(PathBuf, Item)>> {
    let mut found = Vec::new();
    for path in paths {
        // Follows a link that was chosen itself, but none inside a folder.
        let about = std::fs::metadata(path)
            .map_err(|error| format!("{}: {error}", short(path.file_name())))?;
        find(path, &about, &[], &mut found)?;
    }
    if found.is_empty() {
        return Err("there are no files to send".into());
    }
    Ok(found)
}
fn short(name: Option<&std::ffi::OsStr>) -> String {
    let name = name.unwrap_or_default().to_string_lossy();
    name.chars().take(LONGEST_NAME).collect()
}
fn find(
    path: &Path,
    about: &std::fs::Metadata,
    folders: &[String],
    found: &mut Vec<(PathBuf, Item)>,
) -> Said<()> {
    let name = short(path.file_name());
    if about.is_dir() {
        let failed = |error| format!("{name}: {error}");
        let mut inner = folders.to_vec();
        inner.push(name.clone());
        if inner.len() > DEEPEST {
            return Err(format!("{name} is in too many folders"));
        }
        let mut entries = std::fs::read_dir(path)
            .map_err(failed)?
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(failed)?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            // Does not follow links, which could lead out of the folder or around in circles.
            let about = entry.metadata().map_err(failed)?;
            let wanted = about.is_dir() || about.is_file();
            // Finder's own notes about how the folder looks.
            if wanted && entry.file_name() != ".DS_Store" {
                find(&entry.path(), &about, &inner, found)?;
            }
        }
        return Ok(());
    }
    if !about.is_file() {
        return Err(format!("{name} is not a normal file"));
    }
    if about.len() > LARGEST {
        return Err(format!("{name} is larger than 64 GB"));
    }
    if found.len() == MOST {
        return Err(format!("more than {MOST} files cannot be sent at once"));
    }
    let item = Item {
        name,
        size: about.len(),
        folders: folders.to_vec(),
    };
    found.push((path.to_owned(), item));
    Ok(())
}

/// What goes over the stream, and how much of it is contents.
type Piece = (u64, Vec<u8>);

/// Runs on a thread of its own, because disks make it wait.
fn read_files(
    paths: &[PathBuf],
    files: &[Item],
    from: Place,
    give: &mpsc::Sender<Said<Piece>>,
) -> Said<()> {
    let gone = |_| String::new();
    let mut skip = from.bytes;
    let rest = paths.iter().zip(files).skip(from.files as usize);
    for (path, item) in rest {
        let changed = |_| format!("{} changed or could not be read", item.name);
        let mut file = File::open(path).map_err(changed)?;
        let mut hash = Sha256::new();
        let mut left = item.size;
        while left > 0 {
            let mut piece = vec![0; left.min(PIECE as u64) as usize];
            file.read_exact(&mut piece).map_err(changed)?;
            hash.update(&piece);
            left -= piece.len() as u64;
            // The hash is about the whole file, also about what is there already.
            let known = skip.min(piece.len() as u64);
            skip -= known;
            piece.drain(..known as usize);
            if give.is_closed() {
                return Ok(());
            }
            if !piece.is_empty() {
                give.blocking_send(Ok((piece.len() as u64, piece)))
                    .map_err(gone)?;
            }
        }
        give.blocking_send(Ok((0, hash.finalize().to_vec())))
            .map_err(gone)?;
    }
    Ok(())
}

impl Transfers {
    fn expected(&self) -> MutexGuard<'_, Expected> {
        let expected = self.0.expected.lock();
        expected.unwrap_or_else(|error| error.into_inner())
    }
    fn arriving(&self) -> MutexGuard<'_, HashMap<Vec<u8>, Arriving>> {
        let arriving = self.0.arriving.lock();
        arriving.unwrap_or_else(|error| error.into_inner())
    }
    /// Whether files that broke off can still go on.
    pub fn waits(&self, key: &[u8]) -> bool {
        matches!(self.arriving().get(key), Some(Arriving::Waits(..)))
    }
    /// Deletes what arrived of files that broke off.
    pub fn forget(&self, key: &[u8]) {
        let mut arriving = self.arriving();
        if matches!(arriving.get(key), Some(Arriving::Waits(..))) {
            arriving.remove(key);
        }
    }
    fn keep(&self, key: Vec<u8>, what: Arriving) {
        self.arriving().insert(key.clone(), what);
        let all = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            sleep(PATIENCE).await;
            let Some(all) = all.upgrade() else { return };
            let all = Self(all);
            let mut arriving = all.arriving();
            // It may have gone on and broken off again since, and then has more time.
            if let Some(Arriving::Waits(_, since) | Arriving::Done(_, since)) = arriving.get(&key) {
                if since.elapsed() >= PATIENCE {
                    arriving.remove(&key);
                }
            }
        });
    }
    /// For a sender that did not hear that all was saved.
    async fn say_done(connection: &Connection, id: &[u8], count: usize) -> Result<()> {
        let mut tx = connection.open_uni().await?;
        tx.write_all(&[ANSWERS]).await?;
        tx.write_all(id).await?;
        let place = Place {
            files: count as u32,
            bytes: 0,
        };
        for answer in [
            Answer::From(place),
            Answer::Accepted(true),
            Answer::Saved(true),
        ] {
            let answer = Some(answer);
            write(&mut tx, &Wire { answer }).await?;
        }
        tx.finish()?;
        tx.stopped().await?;
        Ok(())
    }

    /// Takes over a stream that began with one of `KINDS`. Returns an offer, for `receive`.
    pub async fn arrived(
        &self,
        connection: &Connection,
        kind: u8,
        mut rx: RecvStream,
    ) -> Option<Offered> {
        if kind == ANSWERS {
            let mut id = vec![0; 16];
            timeout(SILENCE, rx.read_exact(&mut id)).await.ok()?.ok()?;
            let waiting = self.expected().remove(&id)?;
            let _ = waiting.send(rx);
            return None;
        }
        let offer: Offer = timeout(DECISION, read(&mut rx, LONGEST_OFFER))
            .await
            .ok()?
            .ok()?;
        let good = offer.id.len() == 16
            && (1..=MOST).contains(&offer.files.len())
            && offer
                .files
                .iter()
                .all(|file| file.size <= LARGEST && file.folders.len() <= DEEPEST)
            && (!offer.copied || total(&offer.files) <= LARGEST_COPY);
        let files = offer.files.into_iter().map(|file| Item {
            name: safe_name(&file.name),
            folders: file.folders.iter().map(|name| safe_name(name)).collect(),
            size: file.size,
        });
        if !good {
            return None;
        }
        let files: Vec<_> = files.collect();
        if offer.again {
            let done = match self.arriving().get(&offer.key) {
                Some(Arriving::Now(moved)) => {
                    moved.notify_one();
                    false
                }
                Some(Arriving::Done(known, _)) => *known == files,
                _ => false,
            };
            if done {
                let telling = Self::say_done(connection, &offer.id, files.len());
                let _ = timeout(SILENCE, telling).await;
                return None;
            }
        }
        Some(Offered {
            connection: connection.clone(),
            id: offer.id,
            files,
            copied: offer.copied,
            key: offer.key,
            again: offer.again,
            transfers: self.clone(),
            rx,
        })
    }

    /// Offer files and send them once the other side wants them. `busy` says whether something
    /// that must not be late uses the connection too. Ends early when `stop` completes. Returns
    /// how many files were sent, which folders can make more than were chosen. After an error the
    /// parcel says whether it can go on over another connection.
    pub async fn send(
        &self,
        connection: &Connection,
        parcel: &mut Parcel,
        busy: impl Fn() -> bool,
        tell: impl Fn(Progress),
        stop: impl Future<Output = ()>,
    ) -> Said<usize> {
        parcel.find().await?;
        if parcel.key.is_empty() {
            parcel.key = vec![0; 16];
            getrandom::fill(&mut parcel.key).map_err(text)?;
        }
        let found = parcel.found.clone().unwrap_or_default();
        let (paths, files): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        if parcel.copied && total(&files) > LARGEST_COPY {
            return Err("more than 100 MB is not copied over. Use Send files for it".into());
        }
        let count = files.len();
        let mut id = vec![0; 16];
        getrandom::fill(&mut id).map_err(text)?;
        let (answered, answers) = oneshot::channel();
        self.expected().insert(id.clone(), answered);
        /// Forgets the offer however this ends.
        struct Forget<'a>(&'a Transfers, Vec<u8>);
        impl Drop for Forget<'_> {
            fn drop(&mut self) {
                self.0.expected().remove(&self.1);
            }
        }
        let _forget = Forget(self, id.clone());
        let mut tx = timeout(SILENCE, connection.open_uni())
            .await
            .map_err(lost)?
            .map_err(lost)?;
        // The keyboard and the screen go first.
        let _ = tx.set_priority(-1);
        let work = async {
            tx.write_all(&[FILES]).await.map_err(lost)?;
            let offer = Offer {
                id,
                files: files.clone(),
                copied: parcel.copied,
                key: parcel.key.clone(),
                again: parcel.begun,
            };
            let long = offer.encoded_len();
            if long > LONGEST_OFFER {
                return Err("these are too many files at once".into());
            }
            write(&mut tx, &offer).await.map_err(lost)?;
            // A long list takes a while on a slow network.
            let wait = SILENCE + Duration::from_secs(long as u64 / 100_000);
            let mut answers = timeout(wait, answers)
                .await
                .map_err(|_| "it did not answer. It may run an older version of NEXUS")?
                .map_err(lost)?;
            let mut from = Place::default();
            loop {
                let wait = DECISION + SILENCE;
                let answer = timeout(wait, read::<Wire>(&mut answers, LONGEST_ANSWER)).await;
                match answer.map_err(lost)?.map_err(lost)?.answer {
                    Some(Answer::Asking(_)) => {}
                    Some(Answer::From(place)) if parcel.begun && place.fits(&files) => {
                        from = place;
                    }
                    Some(Answer::Accepted(true)) => break,
                    Some(Answer::Failed(reason)) => return Err(plain(&reason)),
                    _ => return Err("the other computer declined".into()),
                }
            }
            parcel.begun = true;
            deliver(&mut tx, &mut answers, (paths, &files, from), busy, tell).await
        };
        let result = tokio::select! {
            result = work => result,
            _ = stop => Err(STOPPED.into()),
            _ = connection.closed() => Err(lost("")),
        };
        if result.is_err() {
            let _ = tx.reset(0u32.into());
        }
        result.map(|()| count)
    }
}

/// Text from another computer, short enough to show.
fn plain(text: &str) -> String {
    let text = text.chars().filter(|c| !c.is_control());
    text.take(200).collect()
}

async fn deliver(
    tx: &mut SendStream,
    answers: &mut RecvStream,
    (paths, files, from): (Vec<PathBuf>, &[Item], Place),
    busy: impl Fn() -> bool,
    tell: impl Fn(Progress),
) -> Said<()> {
    let start = from.total(files);
    tell(progress(files, start));
    let (give, mut pieces) = mpsc::channel(4);
    let items = files.to_vec();
    std::thread::spawn(move || {
        if let Err(reason) = read_files(&paths, &items, from, &give) {
            let _ = give.blocking_send(Err(reason));
        }
    });
    let total = total(files);
    let (wrote, mut taken) = watch::channel(start);
    let push = async {
        let mut sent = start;
        while let Some(piece) = pieces.recv().await {
            let (size, bytes) = piece?;
            let ahead = if busy() { AHEAD_BUSY } else { AHEAD };
            let room = taken.wait_for(|taken| sent + size <= taken + ahead);
            drop(room.await.map_err(lost)?);
            if busy() {
                sleep(Duration::from_secs_f64(size as f64 / PACE_BUSY)).await;
            }
            // How it ended is in the answer, which may be here already.
            if tx.write_all(&bytes).await.is_err() {
                return pending().await;
            }
            sent += size;
        }
        let _ = tx.finish();
        pending::<Said<()>>().await
    };
    let hear = async {
        loop {
            match read::<Wire>(answers, LONGEST_ANSWER)
                .await
                .map_err(lost)?
                .answer
            {
                Some(Answer::Taken(count)) if count <= total => {
                    tell(progress(files, count));
                    let _ = wrote.send(count);
                }
                Some(Answer::Saved(true)) => return Ok(()),
                Some(Answer::Failed(reason)) => return Err(plain(&reason)),
                _ => return Err("the other computer sent nonsense".into()),
            }
        }
    };
    tokio::select! {
        result = push => result,
        result = hear => result,
    }
}

enum Part {
    Data(Vec<u8>),
    End([u8; 32]),
}
enum Report {
    Taken(u64),
    Saved(PathBuf),
}

/// Runs on a thread of its own. What is not complete is deleted when this ends.
fn write_files(
    folder: &Path,
    files: &[Item],
    parts: &mut mpsc::Receiver<Part>,
    report: &mpsc::UnboundedSender<Said<Report>>,
) -> Said<()> {
    let mut total = 0;
    // The new folders that the outermost ones of the offer became.
    let mut tops = HashMap::new();
    for item in files {
        let failed = |error| format!("{} could not be saved: {error}", item.name);
        let mut place = folder.to_owned();
        let mut top = None;
        if let Some((first, inner)) = item.folders.split_first() {
            let new = match tops.get(first) {
                Some(new) => new,
                None => {
                    let new = fresh_folder(folder, first).map_err(failed)?;
                    tops.entry(first).or_insert(new)
                }
            };
            place.clone_from(new);
            place.extend(inner);
            std::fs::create_dir_all(&place).map_err(failed)?;
            top = Some(new.clone());
        }
        match write_file(&place, item, parts, report, &mut total) {
            Ok(Some(path)) => drop(report.send(Ok(Report::Saved(top.unwrap_or(path))))),
            other => {
                // Only empty folders can be removed like this.
                for empty in place.ancestors().take(item.folders.len()) {
                    let _ = std::fs::remove_dir(empty);
                }
                return other.map(|_| ());
            }
        }
    }
    Ok(())
}
/// Returns nothing when the sender is gone.
fn write_file(
    place: &Path,
    item: &Item,
    parts: &mut mpsc::Receiver<Part>,
    report: &mpsc::UnboundedSender<Said<Report>>,
    total: &mut u64,
) -> Said<Option<PathBuf>> {
    let failed = |error| format!("{} could not be saved: {error}", item.name);
    let mut file = Incoming::create(place, &item.name, item.size).map_err(failed)?;
    let mut hash = Sha256::new();
    loop {
        match parts.blocking_recv() {
            Some(Part::Data(bytes)) => {
                file.write(&bytes).map_err(failed)?;
                hash.update(&bytes);
                *total += bytes.len() as u64;
                let _ = report.send(Ok(Report::Taken(*total)));
            }
            Some(Part::End(wanted)) => {
                if !file.is_complete() || hash.finalize()[..] != wanted {
                    return Err(format!("{} arrived damaged", item.name));
                }
                return file.finish().map(Some).map_err(failed);
            }
            None => return Ok(None),
        }
    }
}

impl Offered {
    /// Ask with `decide`, then save the files in `folder`, where they never replace any. Returns
    /// where each is, or the new folder that it came in. Files that were complete before it ended early stay.
    pub async fn receive(
        mut self,
        folder: &Path,
        decide: impl Future<Output = Said<bool>>,
        tell: impl Fn(Progress),
        stop: impl Future<Output = ()>,
    ) -> Said<Vec<PathBuf>> {
        let mut tx = timeout(SILENCE, self.connection.open_uni())
            .await
            .map_err(lost)?
            .map_err(lost)?;
        tx.write_all(&[ANSWERS]).await.map_err(lost)?;
        tx.write_all(&self.id).await.map_err(lost)?;
        let say = |answer| Wire {
            answer: Some(answer),
        };
        write(&mut tx, &say(Answer::Asking(true)))
            .await
            .map_err(lost)?;
        let connection = self.connection.clone();
        let agreed = tokio::select! {
            agreed = timeout(DECISION, decide) => agreed.unwrap_or(Ok(false)),
            // The other side gave up, so a late yes must not start anything.
            _ = self.rx.received_reset() => return Err(STOPPED_THERE.into()),
            _ = connection.closed() => return Err(lost("")),
        };
        // Also when nothing waits any more, the other side has to hear why.
        let begun = match agreed {
            Ok(true) => self.work(folder),
            Ok(false) => Err("the other computer declined".into()),
            Err(reason) => Err(reason),
        };
        let result = match begun {
            Ok(mut work) => {
                if self.again {
                    write(&mut tx, &say(Answer::From(work.place)))
                        .await
                        .map_err(lost)?;
                }
                write(&mut tx, &say(Answer::Accepted(true)))
                    .await
                    .map_err(lost)?;
                let moved = Arc::new(Notify::new());
                let can_wait = self.key.len() == 16 && !self.copied;
                if can_wait {
                    let now = Arriving::Now(moved.clone());
                    self.transfers.arriving().insert(self.key.clone(), now);
                }
                let mut broken = false;
                let result = tokio::select! {
                    result = self.save(&mut work, &mut tx, tell) => result,
                    _ = stop => Err(STOPPED.into()),
                    _ = connection.closed() => Err(lost("")),
                    _ = moved.notified() => {
                        broken = true;
                        Err(lost(""))
                    }
                };
                self.transfers.arriving().remove(&self.key);
                broken |= connection.close_reason().is_some();
                // What the disk says is final. Reading ends in the same way for a sender that
                // stopped and for a connection that broke, so the connection decides.
                if can_wait && broken && result.is_err() && !work.give.is_closed() {
                    let files = std::mem::take(&mut self.files);
                    let kept = Arriving::Waits(Kept { files, work }, Instant::now());
                    self.transfers.keep(self.key, kept);
                    return Err(lost(""));
                }
                result
            }
            Err(reason) => Err(reason),
        };
        let last = match &result {
            Ok(_) => Answer::Saved(true),
            Err(reason) => Answer::Failed(reason.clone()),
        };
        let mut heard = false;
        if write(&mut tx, &say(last)).await.is_ok() && tx.finish().is_ok() {
            heard = matches!(timeout(SILENCE, tx.stopped()).await, Ok(Ok(_)));
        }
        if result.is_ok() && !heard && self.key.len() == 16 && !self.copied {
            let done = Arriving::Done(std::mem::take(&mut self.files), Instant::now());
            self.transfers.keep(std::mem::take(&mut self.key), done);
        }
        let _ = self.rx.stop(0u32.into());
        result
    }

    /// Starts to write, or finds what waits.
    fn work(&self, folder: &Path) -> Said<Work> {
        if self.again {
            // Under one lock, so that nobody else takes it in between.
            let mut arriving = self.transfers.arriving();
            return match arriving.remove(&self.key) {
                Some(Arriving::Waits(kept, _)) if kept.files == self.files => Ok(kept.work),
                _ => Err("the other computer no longer has the first part. Send them again".into()),
            };
        }
        let (give, mut parts) = mpsc::channel(8);
        let (report, reports) = mpsc::unbounded_channel();
        let (items, target) = (self.files.clone(), folder.to_owned());
        std::thread::spawn(move || {
            if let Err(reason) = write_files(&target, &items, &mut parts, &report) {
                let _ = report.send(Err(reason));
            }
        });
        Ok(Work {
            give,
            reports,
            saved: Vec::new(),
            place: Place::default(),
        })
    }

    /// Can end at any point without losing track of what the thread got.
    async fn save(
        &mut self,
        work: &mut Work,
        tx: &mut SendStream,
        tell: impl Fn(Progress),
    ) -> Said<Vec<PathBuf>> {
        let files = &self.files;
        let rx = &mut self.rx;
        let Work {
            give,
            reports,
            saved,
            place,
        } = work;
        tell(progress(files, place.total(files)));
        let feed = async {
            let gone = |_| STOPPED_THERE.to_owned();
            for file in files.iter().skip(place.files as usize) {
                let mut left = file.size - place.bytes;
                while left > 0 {
                    let mut piece = vec![0; left.min(PIECE as u64) as usize];
                    let count = rx.read(&mut piece).await.map_err(|_| gone(()))?;
                    let count = count.ok_or_else(|| gone(()))?;
                    piece.truncate(count);
                    if give.send(Part::Data(piece)).await.is_err() {
                        // Why is in the report.
                        return pending().await;
                    }
                    left -= count as u64;
                    place.bytes += count as u64;
                }
                let mut hash = [0; 32];
                rx.read_exact(&mut hash).await.map_err(|_| gone(()))?;
                if give.send(Part::End(hash)).await.is_err() {
                    return pending().await;
                }
                *place = Place {
                    files: place.files + 1,
                    bytes: 0,
                };
            }
            pending::<Said<Vec<PathBuf>>>().await
        };
        let watch = async {
            while saved.len() < files.len() {
                match reports.recv().await.ok_or("saving stopped")?? {
                    Report::Taken(count) => {
                        tell(progress(files, count));
                        let taken = Wire {
                            answer: Some(Answer::Taken(count)),
                        };
                        write(tx, &taken).await.map_err(lost)?;
                    }
                    Report::Saved(path) => saved.push(path),
                }
            }
            Ok(saved.clone())
        };
        tokio::select! {
            result = feed => result,
            result = watch => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Two connected computers, and what arrives at the second one.
    struct Two {
        near: Connection,
        far: Connection,
        here: Transfers,
        there: Transfers,
        give: mpsc::UnboundedSender<Offered>,
        offers: mpsc::UnboundedReceiver<Offered>,
        ends: [quinn::Endpoint; 2],
    }
    fn route(
        connection: &Connection,
        transfers: &Transfers,
        offers: mpsc::UnboundedSender<Offered>,
    ) {
        let (connection, transfers) = (connection.clone(), transfers.clone());
        tokio::spawn(async move {
            while let Ok(mut rx) = connection.accept_uni().await {
                let mut kind = [0];
                rx.read_exact(&mut kind).await.unwrap();
                if let Some(offer) = transfers.arrived(&connection, kind[0], rx).await {
                    let _ = offers.send(offer);
                }
            }
        });
    }
    async fn two() -> Result<Two> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { far_end.accept().await.unwrap().await };
        let (near, far) = tokio::join!(dialing, accepting);
        let (near, far) = (near?, far?);
        let here = Transfers::default();
        let (give, offers) = mpsc::unbounded_channel();
        route(&near, &here, mpsc::unbounded_channel().0);
        let there = Transfers::default();
        route(&far, &there, give.clone());
        Ok(Two {
            near,
            far,
            here,
            there,
            give,
            offers,
            ends: [near_end, far_end],
        })
    }

    impl Two {
        /// Another connection between the same two.
        async fn reconnect(&mut self) -> Result<()> {
            let [near_end, far_end] = &self.ends;
            let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
            let accepting = async { far_end.accept().await.unwrap().await };
            let (near, far) = tokio::join!(dialing, accepting);
            (self.near, self.far) = (near?, far?);
            route(&self.near, &self.here, mpsc::unbounded_channel().0);
            route(&self.far, &self.there, self.give.clone());
            Ok(())
        }
    }

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("nexus-files-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn put(&self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, contents).unwrap();
            path
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|item| item.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    async fn yes() -> Said<bool> {
        Ok(true)
    }
    fn large() -> Vec<u8> {
        (0..5_000_000u32).map(|n| ((n * 31) >> 3) as u8).collect()
    }

    #[tokio::test]
    async fn wanted_files_come_with_the_key_of_the_question() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("wanted-from"), Folder::new("wanted-to"));
        let mut missing = Parcel::wanted(vec![from.0.join("none")], vec![7; 16]);
        assert!(missing.find().await.is_err());
        let mut parcel = Parcel::wanted(vec![from.put("a.txt", b"hello")], vec![7; 16]);
        parcel.find().await.unwrap();
        let sending = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, pending());
        let taking = async {
            let offer = two.offers.recv().await.unwrap();
            assert_eq!((&*offer.key, offer.again), (&[7; 16][..], false));
            offer.receive(&to.0, yes(), |_| {}, pending()).await
        };
        let (sent, taken) = tokio::join!(sending, taking);
        assert_eq!((sent, taken.map(|paths| paths.len())), (Ok(1), Ok(1)));
        assert_eq!(to.names(), ["a.txt"]);
        Ok(())
    }

    #[tokio::test]
    async fn copied_files_are_marked_and_stay_small() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("copied-from"), Folder::new("copied-to"));
        let small = from.put("a.txt", b"hello");
        let mut parcel = Parcel::new(vec![small], true);
        let sending = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, pending());
        let taking = async {
            let offer = two.offers.recv().await.unwrap();
            assert!(offer.copied);
            offer.receive(&to.0, yes(), |_| {}, pending()).await
        };
        let (sent, saved) = tokio::join!(sending, taking);
        assert_eq!((sent?, saved?), (1, vec![to.0.join("a.txt")]));

        // Sparse, so it takes no room.
        let large = from.0.join("large");
        File::create(&large)?.set_len(LARGEST_COPY + 1)?;
        let refused = two
            .here
            .send(
                &two.near,
                &mut Parcel::new(vec![large], true),
                || false,
                |_| {},
                pending(),
            )
            .await;
        assert!(refused.unwrap_err().contains("100 MB"));

        // Nor does it take the word of the other side.
        let mut tx = two.near.open_uni().await?;
        tx.write_all(&[FILES]).await?;
        let item = |size| Item {
            name: "x".into(),
            size,
            folders: vec![],
        };
        let offer = Offer {
            id: vec![1; 16],
            files: vec![item(LARGEST_COPY), item(1)],
            copied: true,
            ..Default::default()
        };
        write(&mut tx, &offer).await?;
        let wait = Duration::from_millis(200);
        assert!(timeout(wait, two.offers.recv()).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn files_arrive_whole_and_replace_none() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("from"), Folder::new("to"));
        let paths = [
            from.put("a.txt", b"hello"),
            from.put("empty", b""),
            from.put("large.bin", &large()),
        ];
        to.put("a.txt", b"mine");
        // Also while the screen is shown, only slower.
        for (busy, count) in [(false, 3), (true, 1)] {
            let last = Mutex::new(None);
            let tell = |now| *last.lock().unwrap() = Some(now);
            let mut parcel = Parcel::new(paths[..count].to_vec(), false);
            let sending = two
                .here
                .send(&two.near, &mut parcel, || busy, tell, pending());
            let receiving = async {
                let offer = two.offers.recv().await.unwrap();
                offer.receive(&to.0, yes(), |_| {}, pending()).await
            };
            let (sent, saved) = tokio::join!(sending, receiving);
            sent?;
            assert_eq!(saved?.len(), count);
            let last = last.lock().unwrap().clone().unwrap();
            assert_eq!((last.percent, last.waiting), (100, 0));
        }
        assert_eq!(
            to.names(),
            ["a 2.txt", "a 3.txt", "a.txt", "empty", "large.bin"]
        );
        assert_eq!(std::fs::read(to.0.join("a.txt"))?, b"mine");
        assert_eq!(std::fs::read(to.0.join("a 2.txt"))?, b"hello");
        assert!(std::fs::read(to.0.join("large.bin"))? == large());
        Ok(())
    }

    #[tokio::test]
    async fn nothing_is_saved_without_a_yes_or_after_a_stop() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("from-no"), Folder::new("to-no"));
        let paths = vec![from.put("large.bin", &large())];

        let mut parcel = Parcel::new(paths.clone(), false);
        let sending = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, pending());
        let receiving = async {
            let offer = two.offers.recv().await.unwrap();
            let no = async { Ok(false) };
            offer.receive(&to.0, no, |_| {}, pending()).await
        };
        let (sent, saved) = tokio::join!(sending, receiving);
        assert!(sent.unwrap_err().contains("declined") && saved.is_err());

        // The sender gives up while the question is open, so the question goes away.
        let soon = sleep(Duration::from_millis(100));
        let mut parcel = Parcel::new(paths.clone(), false);
        let sending = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, soon);
        let receiving = async {
            let offer = two.offers.recv().await.unwrap();
            offer.receive(&to.0, pending(), |_| {}, pending()).await
        };
        let (sent, saved) = timeout(SILENCE, async { tokio::join!(sending, receiving) }).await?;
        assert!(sent.is_err() && saved.is_err());

        // Either side stops on the way.
        for sender in [true, false] {
            let moving = AtomicBool::new(false);
            let started = async |mine: bool| {
                while !mine || !moving.load(Ordering::SeqCst) {
                    sleep(Duration::from_millis(1)).await;
                }
            };
            let tell = |now: Progress| {
                moving.fetch_or(now.percent > 0, Ordering::SeqCst);
            };
            let mut parcel = Parcel::new(paths.clone(), false);
            let sending = two
                .here
                .send(&two.near, &mut parcel, || true, |_| {}, started(sender));
            let receiving = async {
                let offer = two.offers.recv().await.unwrap();
                offer.receive(&to.0, yes(), tell, started(!sender)).await
            };
            let (sent, saved) =
                timeout(SILENCE, async { tokio::join!(sending, receiving) }).await?;
            assert!(sent.is_err() && saved.is_err());
        }
        // The thread that writes may need a moment to clean up.
        sleep(Duration::from_millis(100)).await;
        assert!(to.names().is_empty(), "{:?}", to.names());
        assert!(two.here.expected().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn files_go_on_after_the_connection_broke() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("from-on"), Folder::new("to-on"));
        let paths = vec![
            from.put("first.txt", b"hello"),
            from.put("large.bin", &large()),
            from.put("last.txt", b"bye"),
        ];
        // Known to both sides, or known to the sender alone while the receiver still waits.
        for silent in [false, true] {
            let mut before = Parcel::new(paths.clone(), false);
            let here = two.here.clone();
            let far = AtomicBool::new(false);
            let tell = |now: Progress| {
                far.fetch_or(now.percent >= 20, Ordering::SeqCst);
            };
            let (near, old_far) = (two.near.clone(), two.far.clone());
            // Stays as it is when silent. Dropping it would end the stream, which a connection that
            // is dead cannot tell.
            let mut before_break =
                Box::pin(here.send(&near, &mut before, || true, |_| {}, pending()));
            let mut parcel = Parcel::new(paths.clone(), false);
            let mut first = {
                let offer = tokio::select! {
                    offer = two.offers.recv() => offer.unwrap(),
                    _ = &mut before_break => panic!("it cannot end yet"),
                };
                parcel.key = offer.key.clone();
                parcel.found = Some(look(&paths)?);
                parcel.begun = true;
                let mut receiving = Box::pin(offer.receive(&to.0, yes(), tell, pending()));
                let enough = async {
                    while !far.load(Ordering::SeqCst) {
                        sleep(Duration::from_millis(1)).await;
                    }
                };
                tokio::select! {
                    _ = enough => {}
                    _ = &mut before_break => panic!("it ended"),
                    _ = &mut receiving => panic!("it ended"),
                }
                if !silent {
                    near.close(0u32.into(), b"");
                    assert!((&mut before_break).await.is_err());
                }
                receiving
            };
            let key = parcel.key.clone();
            two.reconnect().await?;
            if !silent {
                assert!((&mut first).await.is_err());
                assert!(two.there.waits(&key));
            }
            let began = Mutex::new(None);
            let tell = |now: Progress| {
                began.lock().unwrap().get_or_insert(now.percent);
            };
            let sending = two
                .here
                .send(&two.near, &mut parcel, || false, |_| {}, pending());
            let receiving = async {
                let offer = two.offers.recv().await.unwrap();
                assert!(offer.again && offer.key == key);
                if silent {
                    assert!((&mut first).await.is_err());
                }
                offer.receive(&to.0, yes(), tell, pending()).await
            };
            let both = async { tokio::join!(sending, receiving) };
            let (sent, saved) = timeout(SILENCE, both).await?;
            assert_eq!((sent?, saved?.len()), (3, 3));
            assert!(began.lock().unwrap().unwrap() >= 20, "from the beginning");
            assert!(two.there.arriving().is_empty());
            drop((before_break, old_far));
            assert!(before.can_go_on() && before.key == key);
        }
        assert_eq!(
            to.names(),
            [
                "first 2.txt",
                "first.txt",
                "large 2.bin",
                "large.bin",
                "last 2.txt",
                "last.txt"
            ]
        );
        for name in ["large.bin", "large 2.bin"] {
            assert!(std::fs::read(to.0.join(name))? == large());
        }
        Ok(())
    }

    #[tokio::test]
    async fn what_waits_can_be_forgotten_and_what_is_done_is_not_sent_again() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("from-done"), Folder::new("to-done"));
        let path = from.put("a.txt", b"hello");
        let mut parcel = Parcel::new(vec![path], false);
        let (sent, saved) = tokio::join!(
            two.here
                .send(&two.near, &mut parcel, || false, |_| {}, pending()),
            async {
                let offer = two.offers.recv().await.unwrap();
                offer.receive(&to.0, yes(), |_| {}, pending()).await
            }
        );
        assert_eq!((sent?, saved?.len()), (1, 1));
        // As if the last word had been lost.
        let items = parcel.found.iter().flatten();
        let items = items.map(|one| one.1.clone()).collect();
        let done = Arriving::Done(items, Instant::now());
        two.there.keep(parcel.key.clone(), done);
        let again = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, pending());
        assert_eq!(timeout(SILENCE, again).await??, 1);
        assert_eq!(to.names(), ["a.txt"]);

        // Nothing waits under this key.
        parcel.key = vec![9; 16];
        let (sent, saved) = tokio::join!(
            two.here
                .send(&two.near, &mut parcel, || false, |_| {}, pending()),
            async {
                let offer = two.offers.recv().await.unwrap();
                offer.receive(&to.0, yes(), |_| {}, pending()).await
            }
        );
        for reason in [sent.map(drop), saved.map(drop)] {
            assert!(reason.unwrap_err().contains("Send them again"));
        }
        assert_eq!(to.names(), ["a.txt"]);
        Ok(())
    }

    #[tokio::test]
    async fn damaged_files_and_bad_offers_are_refused() -> Result<()> {
        let mut two = two().await?;
        let to = Folder::new("to-bad");
        let item = |name: &str, size| Item {
            name: name.into(),
            size,
            folders: vec![],
        };
        let offer = |id: usize, files| Offer {
            id: vec![1; id],
            files,
            ..Default::default()
        };
        let open = async |offer: &Offer| -> Result<SendStream> {
            let mut tx = two.near.open_uni().await?;
            tx.write_all(&[FILES]).await?;
            write(&mut tx, offer).await?;
            Ok(tx)
        };
        for bad in [
            offer(16, vec![]),
            offer(3, vec![item("a", 1)]),
            offer(16, vec![item("a", LARGEST + 1)]),
            offer(16, vec![item("a", 1); MOST + 1]),
            offer(
                16,
                vec![Item {
                    folders: vec!["a".into(); DEEPEST + 1],
                    ..item("a", 1)
                }],
            ),
        ] {
            open(&bad).await?;
        }
        // Somebody listens to the answers, as a real sender does.
        let (answered, _answers) = oneshot::channel();
        two.here.expected().insert(vec![1; 16], answered);
        let mut tx = open(&offer(16, vec![item("../../x\u{202e}.txt", 5)])).await?;
        tx.write_all(b"hello").await?;
        tx.write_all(&[0; 32]).await?;
        let good = two.offers.recv().await.unwrap();
        // The only one that got through, with a name that stays in the folder.
        assert_eq!(good.files, [item("x.txt", 5)]);
        let saved = good.receive(&to.0, yes(), |_| {}, pending()).await;
        assert!(saved.unwrap_err().contains("damaged"));
        sleep(Duration::from_millis(50)).await;
        assert!(to.names().is_empty() && two.offers.try_recv().is_err());
        two.far.close(0u32.into(), b"");
        Ok(())
    }

    #[test]
    fn missing_files_and_empty_folders_are_refused_before_an_offer() {
        let folder = Folder::new("look");
        assert!(look(std::slice::from_ref(&folder.0)).is_err());
        assert!(look(&[folder.0.join("missing")]).is_err());
        assert!(look(&[]).is_err());
        let file = folder.put("a", b"12");
        let found = look(&[file]).unwrap();
        assert_eq!((found[0].1.size, found[0].1.folders.len()), (2, 0));
    }

    #[tokio::test]
    async fn folders_arrive_as_new_folders() -> Result<()> {
        let mut two = two().await?;
        let (from, to) = (Folder::new("from-tree"), Folder::new("to-tree"));
        let trip = from.0.join("Trip");
        std::fs::create_dir_all(trip.join("day 1/raw"))?;
        std::fs::write(trip.join("notes.txt"), "notes")?;
        std::fs::write(trip.join(".DS_Store"), "finder")?;
        std::fs::write(trip.join("day 1/raw/a.txt"), "a")?;
        // Would never end if links were followed.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&from.0, trip.join("loop"))?;
        let single = from.put("single.txt", b"1");
        std::fs::create_dir(to.0.join("Trip"))?;

        let mut parcel = Parcel::new(vec![trip, single], false);
        let sending = two
            .here
            .send(&two.near, &mut parcel, || false, |_| {}, pending());
        let receiving = async {
            let offer = two.offers.recv().await.unwrap();
            offer.receive(&to.0, yes(), |_| {}, pending()).await
        };
        let (sent, saved) = tokio::join!(sending, receiving);
        assert_eq!(sent?, 3);
        let new = to.0.join("Trip 2");
        assert_eq!(saved?, [new.clone(), new.clone(), to.0.join("single.txt")]);
        assert_eq!(to.names(), ["Trip", "Trip 2", "single.txt"]);
        assert_eq!(std::fs::read(new.join("day 1/raw/a.txt"))?, b"a");
        assert_eq!(std::fs::read_dir(&new)?.count(), 2);
        assert_eq!(std::fs::read_dir(to.0.join("Trip"))?.count(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn bad_folders_stay_inside_and_leave_nothing() -> Result<()> {
        let mut two = two().await?;
        let to = Folder::new("to-climb");
        let climbing = Item {
            name: "x".into(),
            size: 1,
            folders: vec!["..".into(), "/etc".into(), "../..".into()],
        };
        let (answered, _answers) = oneshot::channel();
        two.here.expected().insert(vec![1; 16], answered);
        let mut tx = two.near.open_uni().await?;
        tx.write_all(&[FILES]).await?;
        let offer = Offer {
            id: vec![1; 16],
            files: vec![climbing],
            ..Default::default()
        };
        write(&mut tx, &offer).await?;
        tx.write_all(&[7; 33]).await?;
        let offer = two.offers.recv().await.unwrap();
        assert_eq!(offer.files[0].folders, ["file", "etc", "file"]);
        let saved = offer.receive(&to.0, yes(), |_| {}, pending()).await;
        assert!(saved.unwrap_err().contains("damaged"));
        sleep(Duration::from_millis(50)).await;
        assert!(to.names().is_empty(), "{:?}", to.names());
        Ok(())
    }

    #[test]
    fn progress_names_the_file_that_is_on_its_way() {
        let item = |name: &str, size| Item {
            name: name.into(),
            size,
            folders: vec![],
        };
        let files = [item("a", 10), item("b", 30)];
        for (done, name, percent, waiting) in [(0, "a", 0, 1), (10, "b", 25, 0), (40, "b", 100, 0)]
        {
            let name = name.to_owned();
            let wanted = Progress {
                name,
                percent,
                waiting,
            };
            assert_eq!(progress(&files, done), wanted);
        }
    }
}
