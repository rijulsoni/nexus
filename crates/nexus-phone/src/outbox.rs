//! Files this computer sends to the phone: those that the user picked here, and those that someone
//! asked for on the phone, which can do everything else here too.
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(crate) const MAX_SIZE: u64 = 4 * 1024 * 1024 * 1024;
/// Small enough that replies to the phone slip in between, and a few on the way at once.
const PIECE: u64 = 32 * 1024;
const AHEAD: u64 = 4 * PIECE;

/// What the dashboard shows about files going to the phone.
#[derive(Clone, Debug, PartialEq)]
pub struct Sending {
    pub name: String,
    pub done: u64,
    pub size: u64,
    /// How many more files wait behind this one.
    pub waiting: usize,
}

/// How the last file ended. `error` is absent when the phone has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub name: String,
    pub error: Option<String>,
}

/// The part of the outbox that the dashboard and the connection share.
#[derive(Default)]
pub(crate) struct Queue {
    pub(crate) next: VecDeque<Next>,
    pub(crate) sending: Option<Sending>,
    pub(crate) sent: Option<Sent>,
    pub(crate) stop: bool,
}
/// A file that waits for its turn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Next {
    pub(crate) path: PathBuf,
    /// The folders that it belongs into on the phone, with `/` between them.
    pub(crate) within: String,
    /// The phone asked for it.
    pub(crate) wanted: bool,
}
impl Next {
    pub(crate) fn picked(path: PathBuf) -> Self {
        Self {
            path,
            within: String::new(),
            wanted: false,
        }
    }
    pub(crate) fn wanted(path: PathBuf, within: String) -> Self {
        Self {
            path,
            within,
            wanted: true,
        }
    }
}
impl Queue {
    pub(crate) fn end(&mut self, error: Option<String>) {
        if let Some(Sending { name, .. }) = self.sending.take() {
            self.sent = Some(Sent { name, error });
        }
    }
    /// Give up on everything, such as when the phone leaves.
    pub(crate) fn clear(&mut self, reason: &str) {
        self.next.clear();
        self.stop = false;
        self.end(Some(reason.into()));
    }
}

pub(crate) fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.chars().take(200).collect()
}

/// The file being sent on one connection.
pub(crate) struct Outgoing {
    pub(crate) id: u32,
    pub(crate) size: u64,
    /// The phone asked for just this one.
    pub(crate) wanted: bool,
    /// It asked for the folder that has it.
    pub(crate) part: bool,
    file: Option<File>,
    sent: u64,
    taken: u64,
}
impl Outgoing {
    pub(crate) fn open(path: &Path, id: u32) -> io::Result<Self> {
        // Checked before opening, because opening a pipe would wait forever.
        let about = std::fs::metadata(path)?;
        if about.is_dir() {
            return Err(io::Error::other("folders can’t be sent, only files"));
        }
        if !about.is_file() {
            return Err(io::Error::other("this is not a normal file"));
        }
        if about.len() > MAX_SIZE {
            return Err(io::Error::other("the file is larger than 4 GB"));
        }
        Ok(Self {
            id,
            size: about.len(),
            wanted: false,
            part: false,
            file: Some(File::open(path)?),
            sent: 0,
            taken: 0,
        })
    }
    pub(crate) fn has_room(&self) -> bool {
        self.sent < self.size && self.sent - self.taken < AHEAD
    }
    pub(crate) fn is_taken(&self) -> bool {
        self.taken == self.size
    }
    /// The phone has written this much. False when that cannot be true.
    pub(crate) fn took(&mut self, n: u64) -> bool {
        let possible = (self.taken..=self.sent).contains(&n);
        if possible {
            self.taken = n;
        }
        possible
    }
    /// The next piece, after the zero byte that marks contents.
    pub(crate) async fn read(&mut self) -> io::Result<Vec<u8>> {
        let closed = || io::Error::other("the file is closed");
        let mut file = self.file.take().ok_or_else(closed)?;
        let length = PIECE.min(self.size - self.sent);
        let work = move || {
            let mut piece = vec![0; length as usize + 1];
            file.read_exact(&mut piece[1..])
                .map_err(|_| io::Error::other("the file changed or could not be read"))?;
            Ok::<_, io::Error>((file, piece))
        };
        let (file, piece) = tokio::task::spawn_blocking(work)
            .await
            .map_err(io::Error::other)??;
        self.file = Some(file);
        self.sent += length;
        Ok(piece)
    }
}
