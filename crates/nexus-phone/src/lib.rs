//! Control this computer from a phone on the same network.
//!
//! The phone scans a QR code holding a random secret that lives only in memory. Both sides
//! prove they know it in a Noise handshake, and everything after that is encrypted. Turning
//! the feature off, or restarting the app, makes every earlier code useless.
mod apps;
mod input;
mod outbox;
mod server;
mod shelf;
mod view;

pub use input::{system_control, Control, ControlError, PointOn};
pub use nexus_core::Power;
pub use outbox::{Sending, Sent};
pub use server::{start, Computer, Did, Remote};
use shelf::Item;
pub use shelf::{Entry, Folder};
pub use view::{Picture, View};

use serde::{Deserialize, Serialize};

pub const PORT: u16 = 49050;
const NOISE: &str = "Noise_NNpsk0_25519_ChaChaPoly_SHA256";
const PROLOGUE: &[u8] = b"nexus-phone/1";
const MAX_TEXT: usize = 32 * 1024;
const MOST_DISPLAYS: u8 = 16;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NamedKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaKey {
    Play,
    Next,
    Previous,
    Louder,
    Quieter,
    Mute,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase", deny_unknown_fields)]
pub enum FromPhone {
    Hello {
        name: String,
    },
    Ping,
    Move {
        x: f64,
        y: f64,
    },
    Scroll {
        x: f64,
        y: f64,
    },
    /// Go to a place on display `d`, from 0 to 1. The main one is 0.
    Point {
        x: f64,
        y: f64,
        #[serde(default)]
        d: u8,
    },
    Click {
        b: MouseButton,
    },
    /// Hold or release the left button, for dragging.
    Hold {
        on: bool,
    },
    Text {
        s: String,
    },
    Key {
        k: NamedKey,
    },
    /// Three fingers: switch desktops, or show the open windows.
    Swipe {
        d: Way,
    },
    /// One step of a pinch.
    Zoom {
        r#in: bool,
    },
    Media {
        k: MediaKey,
    },
    /// Replace this computer's clipboard.
    SetClip {
        s: String,
    },
    /// A file follows, as sealed messages that start with a zero byte.
    File {
        name: String,
        size: u64,
    },
    /// Give up on the file that is being sent.
    FileStop,
    /// How much of file `id` from this computer has been written.
    Got {
        id: u32,
        n: u64,
    },
    /// All of file `id` is on the phone.
    Saved {
        id: u32,
    },
    /// The phone gave up on file `id`.
    FileError {
        id: u32,
        s: String,
    },
    /// Ask for this computer's clipboard.
    GetClip,
    /// Ask which apps are installed.
    Apps,
    /// Open an installed app by the name in that list.
    Launch {
        name: String,
    },
    /// Lock the screen, which also disconnects the phone.
    Lock,
    /// Lock, sleep or restart.
    Power {
        w: Power,
    },
    /// Show display `d`, in pictures of up to so many pixels.
    Screen {
        w: u16,
        h: u16,
        #[serde(default)]
        d: u8,
    },
    /// The room for the pictures changed, or the display.
    Room {
        w: u16,
        h: u16,
        #[serde(default)]
        d: u8,
    },
    /// Whether what the computer plays comes with the pictures. Not until asked for.
    Hear {
        on: bool,
    },
    /// One more picture was taken.
    Seen,
    /// Stop showing the display.
    ScreenOff,
    /// What is in the folder `n` of `p`, or in `p` itself without a name, or where one can begin
    /// if both are empty. The first `from` entries are left out.
    Look {
        p: String,
        n: String,
        from: u32,
    },
    /// Send the file `n` of the folder `p`, or all files in it if it is a folder.
    Take {
        p: String,
        n: String,
    },
    /// Send no more of what was asked for, after the file that is on its way.
    Untake,
    /// Files and folders with the words `s` in their names, in the folder `p` and all inside, or
    /// wherever one can begin if it is empty.
    Find {
        p: String,
        s: String,
    },
}

impl FromPhone {
    fn is_valid(&self) -> bool {
        let near = |v: &f64| v.is_finite() && v.abs() <= 2000.;
        match self {
            Self::Point { x, y, d } => {
                [x, y].iter().all(|v| (0. ..=1.).contains(*v)) && *d < MOST_DISPLAYS
            }
            // Beyond these is the number that adds a display.
            Self::Screen { d, .. } | Self::Room { d, .. } => *d < MOST_DISPLAYS,
            Self::Move { x, y } | Self::Scroll { x, y } => near(x) && near(y),
            Self::Text { s } | Self::SetClip { s } => s.len() <= MAX_TEXT,
            Self::Hello { name } => name.len() <= 256,
            Self::Launch { name } => name.len() <= 512,
            Self::File { name, .. } => name.len() <= 1024,
            Self::Look { p, n, .. } | Self::Take { p, n } => p.len() + n.len() <= MAX_TEXT,
            Self::Find { p, s } => p.len() <= MAX_TEXT && s.len() <= 1024,
            _ => true,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum ToPhone {
    Hello {
        name: String,
        /// It can show its screen.
        screen: bool,
        /// It knows `Power`.
        power: bool,
        /// It knows `Look` and `Take`.
        files: bool,
        /// It knows `Find` and `Untake`, and takes whole folders in `Take`.
        find: bool,
        /// It knows `Hear` and `d`.
        hear: bool,
    },
    Pong,
    Clip {
        s: String,
    },
    Apps {
        names: Vec<String>,
    },
    Error {
        s: String,
    },
    /// How much of the file has been written.
    Got {
        n: u64,
    },
    /// The file is complete, under this name.
    Saved {
        name: String,
    },
    /// The file was given up.
    FileError {
        s: String,
    },
    /// A file for the phone follows, as sealed messages that start with a zero byte.
    File {
        id: u32,
        name: String,
        size: u64,
        /// The folders that it belongs into, if a whole one was asked for, with `/` between them.
        #[serde(skip_serializing_if = "String::is_empty")]
        within: String,
        /// How many more files wait behind it.
        #[serde(skip_serializing_if = "is_none")]
        left: usize,
    },
    /// Give up on file `id`.
    FileStop {
        id: u32,
    },
    /// Pictures follow as text messages, sealed with this new key.
    Screen {
        k: String,
        /// How many displays there are.
        n: u8,
    },
    /// There are no more pictures, for this reason.
    ScreenOff {
        s: String,
    },
    /// The answer to `Look`. `more` if it did not all fit into one message.
    Folder {
        folder: String,
        parent: String,
        from: u32,
        entries: Vec<Item>,
        more: bool,
    },
    NoFolder {
        s: String,
    },
    /// The answer to `Find`. `more` if there may be others.
    Found {
        folder: String,
        words: String,
        entries: Vec<Item>,
        more: bool,
    },
}
fn is_none(count: &usize) -> bool {
    *count == 0
}
