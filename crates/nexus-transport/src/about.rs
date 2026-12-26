//! What each computer says about itself when a session opens, so that people hear of a version that
//! does not fit before they use it. One short stream. Versions before this one ignore it.
use super::{
    control,
    wake::{self, Card},
    Result,
};
use nexus_control::habits::System;
use quinn::{Connection, RecvStream};
use std::{cmp::Ordering, time::Duration};
use tokio::time::timeout;

/// How the stream begins.
pub const KIND: u8 = b'V';
/// How the stream begins that says how full the battery is.
pub const BATTERY: u8 = b'B';
const STEP: Duration = Duration::from_secs(10);
/// Later versions may say more, but no more than this.
const LONGEST: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// Of the messages for control and the screen. Those must be equal.
    pub version: u32,
    pub system: Option<System>,
}
impl About {
    pub fn here() -> Self {
        Self {
            version: control::VERSION,
            system: System::here(),
        }
    }
    /// How old the other one is, compared with this one.
    pub fn compared(&self) -> Ordering {
        self.version.cmp(&control::VERSION)
    }
}

/// Tell the other computer about this one. With its network cards the other one can wake it.
pub async fn tell(connection: &Connection, about: About, cards: &[Card]) -> Result<()> {
    timeout(STEP, async {
        let mut tx = connection.open_uni().await?;
        let [a, b, c, d] = about.version.to_be_bytes();
        let system = about.system.map_or(0, System::number) as u8;
        tx.write_all(&[KIND, a, b, c, d, system]).await?;
        tx.write_all(cards.as_flattened()).await?;
        tx.finish()?;
        Ok(())
    })
    .await?
}

/// Of the other computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}

/// Tell the other computer how full the battery here is. A version that does not know this drops it.
pub async fn tell_battery(connection: &Connection, now: Battery) -> Result<()> {
    timeout(STEP, async {
        let mut tx = connection.open_uni().await?;
        tx.write_all(&[BATTERY, now.percent, now.plugged.into()])
            .await?;
        tx.finish()?;
        Ok(())
    })
    .await?
}

/// The rest of a stream that began with `BATTERY`. Absent when it makes no sense.
pub async fn read_battery(rx: &mut RecvStream) -> Option<Battery> {
    let said = timeout(STEP, rx.read_to_end(LONGEST)).await.ok()?.ok()?;
    let [percent @ 0..=100, plugged @ 0..=1, ..] = said[..] else {
        return None;
    };
    let plugged = plugged == 1;
    Some(Battery { percent, plugged })
}

/// The rest of a stream that began with `KIND`. Absent when it makes no sense.
pub async fn read(rx: &mut RecvStream) -> Option<(About, Vec<Card>)> {
    let said = timeout(STEP, rx.read_to_end(LONGEST)).await.ok()?.ok()?;
    let [a, b, c, d, system, ref rest @ ..] = said[..] else {
        return None;
    };
    let about = About {
        version: u32::from_be_bytes([a, b, c, d]),
        system: System::from_number(system.into()),
    };
    let (cards, _) = rest.as_chunks();
    let cards = cards.iter().copied().filter(wake::real);
    Some((about, cards.take(wake::MOST).collect()))
}
