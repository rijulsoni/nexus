//! Shows the screen on the phone. Pictures do not go through Noise: the phone would have to open
//! them in slow JavaScript. They have a key of their own, which its web view uses directly.
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use nexus_core::pace::Pace;
use std::{collections::VecDeque, time::Instant};
use tokio::sync::mpsc;

/// So many pictures are on their way at most. More only makes them late.
const UNTAKEN: usize = 3;
/// Small enough that an answer slips in between.
const PIECE: usize = 32 * 1024;
/// The first byte of a piece.
const WHOLE: u8 = 1;
const LAST: u8 = 2;
const SOUND: u8 = 4;

/// H.264 with start codes.
#[derive(Clone, Debug)]
pub struct Picture {
    /// It needs none before it.
    pub whole: bool,
    pub data: Vec<u8>,
}

/// A display as video, or the reason why there is no more of it. All of this is dropped
/// once the phone looks away.
pub struct View {
    pub pictures: mpsc::Receiver<Result<Picture, String>>,
    /// What the computer plays, 48,000 times a second two bytes for the left and two for the right.
    /// What finds no room in it should be left out. May end before the pictures.
    pub sounds: mpsc::Receiver<Vec<u8>>,
    /// How many displays there are.
    pub displays: u8,
    /// Told how many pixels the phone has, and which display it wants. The main one is 0.
    pub resize: Box<dyn Fn(u16, u16, u8) + Send + Sync>,
    /// Told which share of the usual data the network carries.
    pub quality: Box<dyn Fn(f32) + Send + Sync>,
}

pub(crate) struct Showing {
    view: View,
    cipher: Aes256Gcm,
    /// Counts the pieces sealed with this key, so that none can be left out or repeated.
    count: u64,
    pieces: VecDeque<Vec<u8>>,
    untaken: usize,
    pace: Pace,
    hears: bool,
}
pub(crate) enum Next {
    Piece(String),
    Ended(String),
}

impl Showing {
    /// Returns the key for the phone as well.
    pub fn new(view: View) -> Result<(Self, String), String> {
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|error| error.to_string())?;
        let showing = Self {
            view,
            cipher: Aes256Gcm::new(&key.into()),
            count: 0,
            pieces: VecDeque::new(),
            untaken: 0,
            pace: Pace::new(Instant::now()),
            hears: false,
        };
        Ok((showing, STANDARD.encode(key)))
    }

    pub fn displays(&self) -> u8 {
        self.view.displays
    }
    pub fn hear(&mut self, on: bool) {
        self.hears = on;
    }
    pub fn resize(&self, width: u16, height: u16, display: u8) {
        (self.view.resize)(width, height, display);
    }

    pub fn seen(&mut self) {
        // More than were sent is harmless nonsense.
        self.untaken = self.untaken.saturating_sub(1);
        if let Some(share) = self.pace.shown(1, Instant::now()) {
            (self.view.quality)(share);
        }
    }

    /// Never completes when nothing is shown. Nothing is lost when it is dropped before.
    pub async fn next(showing: &mut Option<Self>) -> Next {
        let Some(this) = showing else {
            return std::future::pending().await;
        };
        loop {
            let waiting = !this.pieces.is_empty();
            tokio::select! {
                // Sound goes between the pieces of a picture, because a gap is heard.
                biased;
                Some(sound) = this.view.sounds.recv() => {
                    if this.hears {
                        let mut piece = vec![SOUND];
                        piece.extend(sound);
                        return this.seal(&piece);
                    }
                }
                () = std::future::ready(()), if waiting => {
                    let piece = this.pieces.pop_front().unwrap_or_default();
                    return this.seal(&piece);
                }
                // With too many untaken the encoder waits, and leaves out what is no longer new.
                picture = this.view.pictures.recv(), if !waiting && this.untaken < UNTAKEN => {
                    match picture {
                        Some(Ok(picture)) => this.cut(&picture),
                        Some(Err(reason)) => return Next::Ended(reason),
                        None => {
                            let reason = "The computer stopped showing its screen.";
                            return Next::Ended(reason.into());
                        }
                    }
                }
                else => return std::future::pending().await,
            }
        }
    }

    fn cut(&mut self, picture: &Picture) {
        let kind = if picture.whole { WHOLE } else { 0 };
        for part in picture.data.chunks(PIECE) {
            let mut piece = Vec::with_capacity(part.len() + 1);
            piece.push(kind);
            piece.extend(part);
            self.pieces.push_back(piece);
        }
        if let Some(last) = self.pieces.back_mut() {
            last[0] |= LAST;
            self.untaken += 1;
            self.pace.sent(Instant::now());
        }
    }

    fn seal(&mut self, piece: &[u8]) -> Next {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        match self.cipher.encrypt(&Nonce::from(nonce), piece) {
            Ok(sealed) => Next::Piece(STANDARD.encode(sealed)),
            Err(_) => Next::Ended("The picture could not be encrypted.".into()),
        }
    }
}
