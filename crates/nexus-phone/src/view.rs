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

/// H.264 with start codes.
#[derive(Clone, Debug)]
pub struct Picture {
    /// It needs none before it.
    pub whole: bool,
    pub data: Vec<u8>,
}

/// The main display as video, or the reason why there is no more of it. All of this is dropped
/// once the phone looks away.
pub struct View {
    pub pictures: mpsc::Receiver<Result<Picture, String>>,
    /// Told how many pixels the phone has.
    pub resize: Box<dyn Fn(u16, u16) + Send + Sync>,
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
        };
        Ok((showing, STANDARD.encode(key)))
    }

    pub fn resize(&self, width: u16, height: u16) {
        (self.view.resize)(width, height);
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
        if this.pieces.is_empty() {
            if this.untaken >= UNTAKEN {
                // Meanwhile the encoder waits, and leaves out what is no longer new.
                return std::future::pending().await;
            }
            match this.view.pictures.recv().await {
                Some(Ok(picture)) => this.cut(&picture),
                Some(Err(reason)) => return Next::Ended(reason),
                None => return Next::Ended("The computer stopped showing its screen.".into()),
            }
        }
        this.seal()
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

    fn seal(&mut self) -> Next {
        // Absent only after an empty picture, which says that nothing changed.
        let piece = self.pieces.pop_front().unwrap_or_else(|| vec![0]);
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        match self.cipher.encrypt(&Nonce::from(nonce), piece.as_slice()) {
            Ok(sealed) => Next::Piece(STANDARD.encode(sealed)),
            Err(_) => Next::Ended("The picture could not be encrypted.".into()),
        }
    }
}
