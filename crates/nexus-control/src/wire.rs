//! Messages of `nexus-control/1`. A four-byte big-endian length precedes each one on the
//! stream. A `Motion` is a datagram of its own.
use prost::{Message, Oneof};

/// Every message is small, so a longer one is refused before it is read.
pub const MAX_FRAME: usize = 1024;

/// How far the pointer has gone since the lease began, not where it is on a screen.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Position {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
    #[prost(double, tag = "2")]
    pub x: f64,
    #[prost(double, tag = "3")]
    pub y: f64,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Motion {
    #[prost(uint64, tag = "1")]
    pub lease: u64,
    #[prost(message, optional, tag = "2")]
    pub at: Option<Position>,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Key {
    #[prost(uint32, tag = "1")]
    pub usage: u32,
    #[prost(bool, tag = "2")]
    pub down: bool,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Button {
    /// 1 left, 2 right, 3 middle.
    #[prost(uint32, tag = "1")]
    pub number: u32,
    #[prost(bool, tag = "2")]
    pub down: bool,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Wheel {
    #[prost(double, tag = "1")]
    pub x: f64,
    #[prost(double, tag = "2")]
    pub y: f64,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Beat {}

/// One character to write, whatever keys it would take.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Letter {
    /// Its number in Unicode.
    #[prost(uint32, tag = "1")]
    pub code: u32,
}

/// The pointer comes over from the controlling computer.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Enter {
    /// From 0 at the top of a display to 1 at its bottom.
    #[prost(double, tag = "1")]
    pub height: f64,
}

/// A place on a shared display, from 0 to 1 in each direction.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Point {
    #[prost(double, tag = "1")]
    pub x: f64,
    #[prost(double, tag = "2")]
    pub y: f64,
    /// The number of the display, beginning with 0 for the main one.
    #[prost(uint32, tag = "3")]
    pub display: u32,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct Action {
    #[prost(uint64, tag = "1")]
    pub lease: u64,
    /// Counts up by one from 1.
    #[prost(uint64, tag = "2")]
    pub sequence: u64,
    /// Where the pointer was at that moment.
    #[prost(message, optional, tag = "3")]
    pub at: Option<Position>,
    #[prost(oneof = "action::What", tags = "4, 5, 6, 7, 8, 9, 10, 11")]
    pub what: Option<action::What>,
}
pub mod action {
    use super::*;
    #[derive(Clone, Copy, PartialEq, Oneof)]
    pub enum What {
        #[prost(message, tag = "4")]
        Beat(Beat),
        #[prost(message, tag = "5")]
        Key(Key),
        #[prost(message, tag = "6")]
        Button(Button),
        #[prost(message, tag = "7")]
        Wheel(Wheel),
        #[prost(message, tag = "8")]
        Enter(Enter),
        #[prost(message, tag = "9")]
        Point(Point),
        /// It only watches, and would like to use this computer.
        #[prost(message, tag = "10")]
        Ask(Beat),
        /// Only for a computer that said `Answer::letters`.
        #[prost(message, tag = "11")]
        Letter(Letter),
    }
}

/// The first message, asking for control.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Request {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    /// The edge of the controlled computer that leads back: 1 left, 2 right, 3 top, 4 bottom.
    #[prost(uint32, tag = "2")]
    pub back: u32,
    /// Also show the screen. The controlling computer then opens one more stream, writes a
    /// single byte, and gets video on it.
    #[prost(bool, tag = "3")]
    pub screen: bool,
    /// What the controlling computer runs: 1 macOS, 2 Windows. Zero when it does not say, and
    /// then its shortcuts are not translated.
    #[prost(uint32, tag = "4")]
    pub system: u32,
    /// Also send what the other computer plays, among the pictures of its screen.
    #[prost(bool, tag = "5")]
    pub sound: bool,
    /// It can draw the pointer of the other computer, which is not in the pictures.
    #[prost(bool, tag = "6")]
    pub pointer: bool,
    /// It knows `Answer::changed`.
    #[prost(bool, tag = "7")]
    pub changes: bool,
}

/// From the computer being controlled: a lease first, then the same lease each time the
/// pointer leaves over the edge that leads back, and a reason when it is over.
#[derive(Clone, PartialEq, Message)]
pub struct Answer {
    /// Zero when control was refused or has ended.
    #[prost(uint64, tag = "1")]
    pub lease: u64,
    #[prost(string, tag = "2")]
    pub reason: String,
    /// Where the pointer left, like `Enter::height`.
    #[prost(double, tag = "3")]
    pub height: f64,
    /// How many displays can be seen, once the screen is shown.
    #[prost(uint32, tag = "4")]
    pub displays: u32,
    /// Whether it can add one more, only for the viewer.
    #[prost(bool, tag = "5")]
    pub extra: bool,
    /// It may only watch. Its input is left out here.
    #[prost(bool, tag = "6")]
    pub watching: bool,
    /// Only says what it may do from now on. The pointer has not left.
    #[prost(bool, tag = "7")]
    pub changed: bool,
    /// It knows `Letter`.
    #[prost(bool, tag = "8")]
    pub letters: bool,
}
