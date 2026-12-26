//! A folder that two computers keep the same (`nexus_core::same`), over a session. Each asks the
//! other for the list of its files, and then for those that it lacks. Nobody sends anything that
//! was not asked for.
use super::{Error, Result};
use nexus_core::same::{hex, Entry};
use prost::{Message, Oneof};
use quinn::{Connection, RecvStream};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{
    sync::{oneshot, Semaphore},
    time::{sleep, timeout},
};

const ASKS: u8 = b'Y';
const TELLS: u8 = b'y';
/// How the streams begin that belong here.
pub const KINDS: [u8; 2] = [ASKS, TELLS];
/// A list of twenty thousand files with long names.
const LONGEST: usize = 16 * 1024 * 1024;
const LONGEST_QUESTION: usize = 16 * 1024;
const STEP: Duration = Duration::from_secs(10);
/// Without a single byte.
const PATIENCE: Duration = Duration::from_secs(30);
const AT_ONCE: usize = 2;
const PIECE: usize = 64 * 1024;
/// How long to wait after each piece while the keyboard or the screen goes over this connection
/// too. About 3 MB a second remain.
const PAUSE: Duration = Duration::from_millis(22);
/// The other side has no folder for this computer.
pub const NO_FOLDER: &str = "no folder there";
pub const SILENT: &str = "it did not answer";

#[derive(Clone, PartialEq, Message)]
struct Ask {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(oneof = "Question", tags = "2, 3")]
    question: Option<Question>,
}
#[derive(Clone, PartialEq, Oneof)]
enum Question {
    #[prost(message, tag = "2")]
    List(List),
    #[prost(message, tag = "3")]
    File(Wanted),
}
#[derive(Clone, PartialEq, Message)]
struct List {
    /// The mark of the folder of the one who asks.
    #[prost(string, tag = "1")]
    folder: String,
    /// The SHA-256 of the last list, which need not come again.
    #[prost(bytes = "vec", tag = "2")]
    known: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
struct Wanted {
    #[prost(string, tag = "1")]
    path: String,
    #[prost(string, tag = "2")]
    hash: String,
}
/// Begins every answer, after its length in four bytes. A list or the file follows.
#[derive(Clone, PartialEq, Message)]
struct Tell {
    /// Why not. Empty if all is well.
    #[prost(string, tag = "1")]
    failed: String,
    /// Of the folder over there.
    #[prost(string, tag = "2")]
    folder: String,
    /// The list is still the known one, and does not follow.
    #[prost(bool, tag = "3")]
    same: bool,
}
#[derive(Clone, PartialEq, Message)]
struct Files {
    #[prost(message, repeated, tag = "1")]
    files: Vec<Line>,
}
#[derive(Clone, PartialEq, Message)]
struct Line {
    #[prost(string, tag = "1")]
    path: String,
    #[prost(string, tag = "2")]
    hash: String,
    #[prost(string, tag = "3")]
    both: String,
    #[prost(uint64, tag = "4")]
    size: u64,
    #[prost(uint64, tag = "5")]
    changed: u64,
}

/// What the folder over there has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct There {
    pub folder: String,
    pub files: Vec<Entry>,
    known: Vec<u8>,
}

/// How this computer answers.
pub struct Answers<L, F, B> {
    /// The mark of its folder and what is in it. It learns the mark of the other folder.
    pub list: L,
    /// Opens the file with this path and SHA-256, if it is in the folder.
    pub file: F,
    /// Whether the connection is needed for something more urgent.
    pub busy: B,
}

type Said<T> = std::result::Result<T, String>;
fn lost(_: impl std::fmt::Display) -> String {
    "the connection ended".into()
}

/// Brings answers to the questions they belong to. One for all connections.
#[derive(Clone)]
pub struct Keeping(Arc<Shared>);
struct Shared {
    expected: Mutex<HashMap<Vec<u8>, oneshot::Sender<RecvStream>>>,
    answering: Arc<Semaphore>,
}
impl Default for Keeping {
    fn default() -> Self {
        Self(Arc::new(Shared {
            expected: Mutex::default(),
            answering: Arc::new(Semaphore::new(AT_ONCE)),
        }))
    }
}

impl Keeping {
    fn expected(&self) -> MutexGuard<'_, HashMap<Vec<u8>, oneshot::Sender<RecvStream>>> {
        let expected = self.0.expected.lock();
        expected.unwrap_or_else(|error| error.into_inner())
    }

    async fn ask(&self, connection: &Connection, question: Question) -> Said<(Tell, RecvStream)> {
        let mut id = vec![0; 16];
        getrandom::fill(&mut id).map_err(|error| error.to_string())?;
        let (answered, answer) = oneshot::channel();
        self.expected().insert(id.clone(), answered);
        /// Forgets the question however this ends.
        struct Forget<'a>(&'a Keeping, Vec<u8>);
        impl Drop for Forget<'_> {
            fn drop(&mut self) {
                self.0.expected().remove(&self.1);
            }
        }
        let _forget = Forget(self, id.clone());
        let ask = Ask {
            id,
            question: Some(question),
        };
        let asking = async {
            let mut tx = connection.open_uni().await?;
            let _ = tx.set_priority(-1);
            tx.write_all(&[ASKS]).await?;
            tx.write_all(&ask.encode_to_vec()).await?;
            tx.finish()?;
            Result::Ok(())
        };
        timeout(STEP, asking).await.map_err(lost)?.map_err(lost)?;
        let answer = timeout(PATIENCE, answer).await;
        let mut rx = answer.map_err(|_| SILENT.to_owned())?.map_err(lost)?;
        let head = async {
            let mut size = [0; 4];
            rx.read_exact(&mut size).await?;
            let size = u32::from_be_bytes(size) as usize;
            if size > LONGEST_QUESTION {
                return Err(Error::other("too long").into());
            }
            let mut head = vec![0; size];
            rx.read_exact(&mut head).await?;
            Result::Ok(Tell::decode(&*head)?)
        };
        let tell = timeout(PATIENCE, head).await.map_err(lost)?.map_err(lost)?;
        if tell.failed.is_empty() {
            return Ok((tell, rx));
        }
        let plain = tell.failed.chars().filter(|c| !c.is_control());
        Err(plain.take(200).collect())
    }

    /// What the other side has, for the folder here with this mark. Brings `there` up to date.
    pub async fn list(&self, connection: &Connection, folder: &str, there: &mut There) -> Said<()> {
        let list = List {
            folder: folder.into(),
            known: there.known.clone(),
        };
        let (tell, mut rx) = self.ask(connection, Question::List(list)).await?;
        // Someone may have chosen another folder with the same files.
        there.folder = tell.folder.chars().take(64).collect();
        if tell.same {
            return Ok(());
        }
        let mut body = Vec::new();
        while let Some(piece) = piece(&mut rx).await? {
            body.extend_from_slice(&piece);
            if body.len() > LONGEST {
                return Err("the folder there has too many files".into());
            }
        }
        let files = Files::decode(&*body).map_err(lost)?.files;
        *there = There {
            folder: std::mem::take(&mut there.folder),
            files: files.into_iter().map(Line::into).collect(),
            known: Sha256::digest(&body).to_vec(),
        };
        Ok(())
    }

    /// Writes a file from there to `to`. It is whole and has this SHA-256 if this succeeds.
    pub async fn get(
        &self,
        connection: &Connection,
        (path, hash, size): (&str, &str, u64),
        to: &mut File,
        progress: impl Fn(u64),
    ) -> Said<()> {
        let wanted = Wanted {
            path: path.into(),
            hash: hash.into(),
        };
        let (_, mut rx) = self.ask(connection, Question::File(wanted)).await?;
        let (mut sum, mut got) = (Sha256::new(), 0);
        while let Some(piece) = piece(&mut rx).await? {
            got += piece.len() as u64;
            // It would fill the disk otherwise.
            if got > size {
                break;
            }
            sum.update(&piece);
            to.write_all(&piece).map_err(|error| error.to_string())?;
            progress(got);
        }
        if got != size || hex(&sum.finalize()) != hash {
            return Err("the file changed on the way".into());
        }
        // Before it takes the place of another one.
        to.sync_all().map_err(|error| error.to_string())
    }

    /// Takes over a stream that began with one of `KINDS`.
    pub async fn arrived(
        &self,
        connection: &Connection,
        kind: u8,
        mut rx: RecvStream,
        answers: Answers<
            impl FnOnce(&str) -> Said<(String, Vec<Entry>)>,
            impl FnOnce(&str, &str) -> Said<File>,
            impl Fn() -> bool,
        >,
    ) -> Result<()> {
        if kind == TELLS {
            let mut id = vec![0; 16];
            timeout(STEP, rx.read_exact(&mut id)).await??;
            if let Some(waiting) = self.expected().remove(&id) {
                let _ = waiting.send(rx);
            }
            return Ok(());
        }
        let body = timeout(STEP, rx.read_to_end(LONGEST_QUESTION)).await??;
        let ask = Ask::decode(&*body)?;
        if ask.id.len() != 16 {
            return Err(Error::other("unknown question").into());
        }
        let mut tell = Tell::default();
        let mut follows: Option<Box<dyn Read + Send>> = None;
        let turn = self.0.answering.clone().try_acquire_owned();
        let answer = match (&turn, ask.question) {
            (Err(_), _) => Err("it is still busy with earlier questions".to_owned()),
            (_, Some(Question::List(list))) => (answers.list)(&list.folder).map(|(id, files)| {
                let files = files.into_iter().map(Line::from).collect();
                let body = Files { files }.encode_to_vec();
                tell.folder = id;
                tell.same = Sha256::digest(&body).as_slice() == list.known;
                if !tell.same {
                    follows = Some(Box::new(std::io::Cursor::new(body)));
                }
            }),
            (_, Some(Question::File(wanted))) => (answers.file)(&wanted.path, &wanted.hash)
                .map(|file| follows = Some(Box::new(file))),
            (_, None) => Err("it does not know this question".to_owned()),
        };
        tell.failed = answer.err().unwrap_or_default();
        let head = tell.encode_to_vec();
        let begin = async {
            let mut tx = connection.open_uni().await?;
            // The keyboard and the screen go first.
            let _ = tx.set_priority(-2);
            tx.write_all(&[TELLS]).await?;
            tx.write_all(&ask.id).await?;
            tx.write_all(&(head.len() as u32).to_be_bytes()).await?;
            tx.write_all(&head).await?;
            Result::Ok(tx)
        };
        let mut tx = timeout(PATIENCE, begin).await??;
        if let Some(mut from) = follows {
            let mut piece = vec![0; PIECE];
            loop {
                let size = from.read(&mut piece)?;
                if size == 0 {
                    break;
                }
                timeout(PATIENCE, tx.write_all(&piece[..size])).await??;
                if (answers.busy)() {
                    sleep(PAUSE).await;
                }
            }
        }
        tx.finish()?;
        Ok(())
    }
}

/// The next bytes, or nothing at the end.
async fn piece(rx: &mut RecvStream) -> Said<Option<Vec<u8>>> {
    let next = timeout(PATIENCE, rx.read_chunk(PIECE, true)).await;
    let next = next.map_err(lost)?.map_err(lost)?;
    Ok(next.map(|chunk| chunk.bytes.to_vec()))
}

impl From<Line> for Entry {
    fn from(line: Line) -> Self {
        Self {
            path: line.path,
            hash: line.hash,
            both: line.both,
            size: line.size,
            changed: line.changed,
        }
    }
}
impl From<Entry> for Line {
    fn from(entry: Entry) -> Self {
        Self {
            path: entry.path,
            hash: entry.hash,
            both: entry.both,
            size: entry.size,
            changed: entry.changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn lists_and_files_come_only_when_asked_for() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { far_end.accept().await.unwrap().await };
        let (near, far) = tokio::join!(dialing, accepting);
        let (near, far) = (near?, far?);

        let folder = std::env::temp_dir().join(format!("nexus-keeping-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        let content = vec![7u8; 3 * PIECE + 5];
        std::fs::write(folder.join("big"), &content)?;
        let hash = hex(&Sha256::digest(&content));
        let entry = Entry {
            path: "big".into(),
            hash: hash.clone(),
            both: String::new(),
            size: content.len() as u64,
            changed: 5,
        };
        let open = Arc::new(AtomicBool::new(false));
        let here = Keeping::default();
        for (connection, keeping) in [(near.clone(), here.clone()), (far, Keeping::default())] {
            let (open, entry, big) = (open.clone(), entry.clone(), folder.join("big"));
            tokio::spawn(async move {
                while let Ok(mut rx) = connection.accept_uni().await {
                    let mut kind = [0];
                    rx.read_exact(&mut kind).await.unwrap();
                    let answers = Answers {
                        list: |folder: &str| {
                            assert_eq!(folder, "mine");
                            let list = ("theirs".to_owned(), vec![entry.clone()]);
                            let open = open.load(Ordering::SeqCst);
                            open.then_some(list).ok_or(NO_FOLDER.to_owned())
                        },
                        file: |path: &str, hash: &str| {
                            let right = path == entry.path && hash == entry.hash;
                            let file = right.then(|| File::open(&big).unwrap());
                            file.ok_or("it is not there any more".to_owned())
                        },
                        busy: || true,
                    };
                    keeping
                        .arrived(&connection, kind[0], rx, answers)
                        .await
                        .unwrap();
                }
            });
        }
        let mut there = There::default();
        let none = here.list(&near, "mine", &mut there).await;
        assert_eq!(none, Err(NO_FOLDER.into()));
        open.store(true, Ordering::SeqCst);
        here.list(&near, "mine", &mut there).await.unwrap();
        assert_eq!((&*there.folder, &*there.files), ("theirs", &[entry][..]));
        // The second time it need not come again.
        let before = there.clone();
        here.list(&near, "mine", &mut there).await.unwrap();
        assert_eq!(there, before);

        let size = content.len() as u64;
        let target = folder.join("copy");
        let mut to = File::create(&target)?;
        let got = here.get(&near, ("big", &hash, size), &mut to, |_| {}).await;
        assert_eq!(got, Ok(()));
        assert_eq!(std::fs::read(&target)?, content);
        assert!(here
            .get(&near, ("other", &hash, size), &mut to, |_| {})
            .await
            .is_err());
        // More than was said, or something else.
        assert!(here
            .get(&near, ("big", &hash, size - 1), &mut to, |_| {})
            .await
            .is_err());
        std::fs::write(folder.join("big"), vec![8u8; content.len()])?;
        let changed = here.get(&near, ("big", &hash, size), &mut to, |_| {}).await;
        assert!(changed.unwrap_err().contains("changed"));
        assert!(here.expected().is_empty());
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }
}
