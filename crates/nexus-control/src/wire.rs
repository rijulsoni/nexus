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
    #[prost(oneof = "action::What", tags = "4, 5, 6, 7")]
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
    }
}

/// The first message, asking for control.
#[derive(Clone, Copy, PartialEq, Message)]
pub struct Request {
    #[prost(uint32, tag = "1")]
    pub version: u32,
}

/// From the computer being controlled: a lease first, and a reason when it is over.
#[derive(Clone, PartialEq, Message)]
pub struct Answer {
    /// Zero when control was refused or has ended.
    #[prost(uint64, tag = "1")]
    pub lease: u64,
    #[prost(string, tag = "2")]
    pub reason: String,
}
