//! One ordered diagnostic stream per authenticated connection.
use nexus_protocol::{Envelope, Kind, VERSION};
use std::io::{Error, ErrorKind, Result};

pub struct Session {
    id: [u8; 16],
    next: u64,
}

impl Session {
    pub fn new(id: [u8; 16]) -> Self {
        Self { id, next: 1 }
    }

    pub fn request(&self) -> Envelope {
        Envelope {
            version: VERSION,
            kind: if self.next == 1 {
                Kind::Hello
            } else {
                Kind::Ping
            } as i32,
            sequence: self.next,
            session: self.id.to_vec(),
            diagnostics: true,
        }
    }

    fn reply(&self) -> Envelope {
        Envelope {
            kind: if self.next == 1 {
                Kind::HelloAck
            } else {
                Kind::Pong
            } as i32,
            ..self.request()
        }
    }

    fn advance(&mut self, received: &Envelope, expected: Envelope) -> Result<()> {
        if *received != expected {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "unexpected diagnostic message",
            ));
        }
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| Error::other("session exhausted"))?;
        Ok(())
    }

    pub fn respond(&mut self, request: &Envelope) -> Result<Envelope> {
        let reply = self.reply();
        self.advance(request, self.request())?;
        Ok(reply)
    }

    pub fn confirm(&mut self, reply: &Envelope) -> Result<()> {
        self.advance(reply, self.reply())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_replay_wrong_session_and_early_ping() {
        let mut client = Session::new([1; 16]);
        let mut server = Session::new([1; 16]);
        let hello = client.request();
        assert!(server.respond(&Session::new([2; 16]).request()).is_err());
        assert!(server
            .respond(&Envelope {
                kind: Kind::Ping as i32,
                ..hello.clone()
            })
            .is_err());
        let ack = server.respond(&hello).unwrap();
        assert!(server.respond(&hello).is_err());
        client.confirm(&ack).unwrap();
        assert!(client.confirm(&ack).is_err());
        let pong = server.respond(&client.request()).unwrap();
        assert_eq!(pong.kind(), Kind::Pong);
        client.confirm(&pong).unwrap();
    }
}

pub mod change;
pub mod config;
pub mod files;
pub mod history;
pub mod pace;
pub mod prefs;
pub mod quiet;
pub mod same;

/// What one device can ask a computer to do with itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Power {
    Lock,
    Sleep,
    Restart,
}
