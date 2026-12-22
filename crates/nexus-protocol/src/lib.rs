//! V1 diagnostic messages. A four-byte big-endian length precedes each payload.
use prost::Message;
use std::io::{Error, ErrorKind, Result};

pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, prost::Enumeration, Debug)]
#[repr(i32)]
pub enum Kind {
    Unspecified = 0,
    Hello = 1,
    HelloAck = 2,
    Ping = 3,
    Pong = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct Envelope {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(enumeration = "Kind", tag = "2")]
    pub kind: i32,
    #[prost(uint64, tag = "3")]
    pub sequence: u64,
    #[prost(bytes = "vec", tag = "4")]
    pub session: Vec<u8>,
    #[prost(bool, tag = "5")]
    pub diagnostics: bool,
}

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidData, "invalid v1 diagnostic envelope")
}

pub fn checked_len(header: [u8; 4]) -> Result<usize> {
    let size = u32::from_be_bytes(header) as usize;
    if !(1..=MAX_FRAME).contains(&size) {
        return Err(invalid());
    }
    Ok(size)
}

impl Envelope {
    fn validate(&self) -> Result<()> {
        if self.version != VERSION
            || self.kind() == Kind::Unspecified
            || self.session.len() != 16
            || !self.diagnostics
            || self.sequence == 0
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn frame(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut buf = (self.encoded_len() as u32).to_be_bytes().to_vec();
        self.encode(&mut buf).map_err(|_| invalid())?;
        Ok(buf)
    }

    pub fn parse(payload: &[u8]) -> Result<Self> {
        if payload.len() > MAX_FRAME {
            return Err(invalid());
        }
        let msg = Self::decode(payload).map_err(|_| invalid())?;
        msg.validate()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_before_allocation() {
        for size in [0u32, 65537, u32::MAX] {
            assert!(checked_len(size.to_be_bytes()).is_err());
        }
        assert_eq!(checked_len(65536u32.to_be_bytes()).unwrap(), MAX_FRAME);
    }
    #[test]
    fn rejects_bad_wire_data() {
        let good = Envelope {
            version: 1,
            kind: 1,
            sequence: 1,
            session: vec![1; 16],
            diagnostics: true,
        };
        let frame = good.frame().unwrap();
        assert_eq!(Envelope::parse(&frame[4..]).unwrap(), good);
        for end in 4..frame.len() {
            assert!(Envelope::parse(&frame[4..end]).is_err());
        }
        for bad in [
            Envelope {
                version: 2,
                ..good.clone()
            },
            Envelope {
                kind: 99,
                ..good.clone()
            },
            Envelope {
                diagnostics: false,
                ..good.clone()
            },
            Envelope {
                session: vec![],
                ..good.clone()
            },
            Envelope {
                sequence: 0,
                ..good
            },
        ] {
            assert!(Envelope::parse(&bad.encode_to_vec()).is_err());
        }
    }
}
