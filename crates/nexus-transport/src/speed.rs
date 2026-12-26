//! How fast a connection is, measured by sending bytes that mean nothing for a moment, first one
//! way and then the other. The computer that is asked only counts them, or sends as many back.
use super::{Error, Result};
use quinn::{Connection, RecvStream, SendStream};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    sync::{oneshot, Semaphore},
    time::timeout,
};

const ASKS: u8 = b'T';
const TELLS: u8 = b't';
/// How the streams begin that belong here.
pub const KINDS: [u8; 2] = [ASKS, TELLS];
/// What is asked for: to count what follows, or to send something.
const COUNT: u8 = 1;
const SEND: u8 = 2;
/// How long each way takes, and how much is sent at most, because it may cost money.
const SPAN: Duration = Duration::from_millis(1500);
pub const MOST: usize = 48 * 1024 * 1024;
const PIECE: usize = 64 * 1024;
const PATIENCE: Duration = Duration::from_secs(8);

/// What was found out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// In megabits a second, to the other computer and back from it.
    pub up: f64,
    pub down: f64,
    /// How long a message and its answer take, in milliseconds, before and while the line is full.
    pub quiet: f64,
    pub busy: f64,
    /// The share of packets from here that got lost, from 0 to 1.
    pub lost: f64,
}

type Said<T> = std::result::Result<T, String>;
fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Brings answers to the questions they belong to. One for all connections.
#[derive(Clone)]
pub struct Speed(Arc<Shared>);
struct Shared {
    expected: Mutex<HashMap<Vec<u8>, oneshot::Sender<RecvStream>>>,
    /// One at a time in each direction, or they would measure each other.
    asking: Semaphore,
    answering: Semaphore,
}
impl Default for Speed {
    fn default() -> Self {
        Self(Arc::new(Shared {
            expected: Mutex::default(),
            asking: Semaphore::new(1),
            answering: Semaphore::new(1),
        }))
    }
}

/// In megabits a second.
fn rate(bytes: usize, took: Duration) -> f64 {
    bytes as f64 * 8. / took.as_secs_f64().max(0.000_1) / 1_000_000.
}

/// Sends for a moment.
async fn fill(tx: &mut SendStream) -> Result<()> {
    let piece = vec![0; PIECE];
    let (began, mut sent) = (Instant::now(), 0);
    while sent < MOST && began.elapsed() < SPAN {
        // A slow line may not take a whole piece in that time.
        match timeout(SPAN, tx.write(&piece)).await {
            Ok(count) => sent += count?,
            Err(_) => break,
        }
    }
    tx.finish()?;
    Ok(())
}
/// Counts what comes, from when it begins to come, and how long that took.
async fn count(rx: &mut RecvStream) -> Result<(usize, Duration)> {
    let mut piece = vec![0; PIECE];
    let (mut began, mut last, mut all) = (None, Duration::ZERO, 0);
    while let Some(count) = rx.read(&mut piece).await? {
        let began = *began.get_or_insert_with(Instant::now);
        all += count;
        last = began.elapsed();
        if all > MOST + PIECE {
            return Err(Error::other("too much came").into());
        }
    }
    Ok((all, last))
}

impl Speed {
    fn expected(&self) -> MutexGuard<'_, HashMap<Vec<u8>, oneshot::Sender<RecvStream>>> {
        let expected = self.0.expected.lock();
        expected.unwrap_or_else(|error| error.into_inner())
    }

    async fn ask(&self, connection: &Connection, what: u8) -> Result<RecvStream> {
        let mut id = vec![0; 16];
        getrandom::fill(&mut id).map_err(Error::other)?;
        let (answered, answer) = oneshot::channel();
        self.expected().insert(id.clone(), answered);
        /// Forgets the question however this ends.
        struct Forget<'a>(&'a Speed, Vec<u8>);
        impl Drop for Forget<'_> {
            fn drop(&mut self) {
                self.0.expected().remove(&self.1);
            }
        }
        let _forget = Forget(self, id.clone());
        let mut tx = connection.open_uni().await?;
        // The keyboard and the screen go first.
        let _ = tx.set_priority(-1);
        tx.write_all(&[ASKS]).await?;
        tx.write_all(&id).await?;
        tx.write_all(&[what]).await?;
        if what == COUNT {
            fill(&mut tx).await?;
        } else {
            tx.finish()?;
        }
        Ok(answer.await?)
    }

    pub async fn measure(&self, connection: &Connection) -> Said<Found> {
        let Ok(_turn) = self.0.asking.try_acquire() else {
            return Err("a test is already going on".into());
        };
        let silent = |_| {
            "that computer did not answer. It may be busy, or have an older version of NEXUS"
                .to_owned()
        };
        let gone = |_: Box<dyn std::error::Error + Send + Sync>| "the connection ended".to_owned();
        let quiet = connection.rtt();
        let before = connection.stats().path;
        let up = async {
            let mut rx = self.ask(connection, COUNT).await?;
            let mut told = [0; 16];
            rx.read_exact(&mut told).await?;
            let (bytes, took) = told.split_at(8);
            let number = |part: &[u8]| part.try_into().map_or(0, u64::from_be_bytes);
            Ok((
                number(bytes) as usize,
                Duration::from_micros(number(took)),
                connection.rtt(),
            ))
        };
        let work = async {
            let up: Result<(usize, Duration, Duration)> =
                timeout(PATIENCE, up).await.map_err(silent)?;
            let (bytes, took, busy) = up.map_err(gone)?;
            let after = connection.stats().path;
            let down = async {
                let mut rx = self.ask(connection, SEND).await?;
                count(&mut rx).await
            };
            let (came, needed) = timeout(PATIENCE, down)
                .await
                .map_err(silent)?
                .map_err(gone)?;
            let sent = after.sent_packets.saturating_sub(before.sent_packets);
            let lost = after.lost_packets.saturating_sub(before.lost_packets);
            Ok(Found {
                up: rate(bytes, took),
                down: rate(came, needed),
                quiet: quiet.as_secs_f64() * 1000.,
                busy: busy.max(connection.rtt()).as_secs_f64() * 1000.,
                lost: lost as f64 / sent.max(1) as f64,
            })
        };
        tokio::select! {
            result = work => result,
            _ = connection.closed() => Err("the connection ended".into()),
        }
    }

    /// Takes over a stream that began with one of `KINDS`.
    pub async fn arrived(&self, connection: &Connection, kind: u8, mut rx: RecvStream) -> Said<()> {
        let mut id = vec![0; 16];
        timeout(PATIENCE, rx.read_exact(&mut id))
            .await
            .map_err(text)?
            .map_err(text)?;
        if kind == TELLS {
            if let Some(waiting) = self.expected().remove(&id) {
                let _ = waiting.send(rx);
            }
            return Ok(());
        }
        let Ok(_turn) = self.0.answering.try_acquire() else {
            return Err("busy".into());
        };
        let work = async {
            let mut what = [0];
            rx.read_exact(&mut what).await?;
            let told = match what[0] {
                COUNT => {
                    let (bytes, took) = count(&mut rx).await?;
                    let took = took.as_micros() as u64;
                    [(bytes as u64).to_be_bytes(), took.to_be_bytes()].concat()
                }
                SEND => Vec::new(),
                _ => return Err(Error::other("unknown question").into()),
            };
            let mut tx = connection.open_uni().await?;
            let _ = tx.set_priority(-1);
            tx.write_all(&[TELLS]).await?;
            tx.write_all(&id).await?;
            if what[0] == SEND {
                return fill(&mut tx).await;
            }
            tx.write_all(&told).await?;
            tx.finish()?;
            Ok(())
        };
        let result: Result<()> = timeout(PATIENCE, work).await.map_err(text)?;
        result.map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity};

    #[tokio::test]
    async fn both_ways_are_measured_and_silence_is_told() -> Result<()> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { far_end.accept().await.unwrap().await };
        let (near, far) = tokio::join!(dialing, accepting);
        let (near, far) = (near?, far?);
        let here = Speed::default();
        for (connection, speed) in [(near.clone(), here.clone()), (far, Speed::default())] {
            tokio::spawn(async move {
                while let Ok(mut rx) = connection.accept_uni().await {
                    let mut kind = [0];
                    rx.read_exact(&mut kind).await.unwrap();
                    let (connection, speed) = (connection.clone(), speed.clone());
                    tokio::spawn(async move {
                        let _ = speed.arrived(&connection, kind[0], rx).await;
                    });
                }
            });
        }
        let (first, second) = tokio::join!(here.measure(&near), here.measure(&near));
        let found = first.unwrap();
        assert!(second.unwrap_err().contains("already"));
        assert!(found.up > 1. && found.down > 1., "{found:?}");
        assert!(found.quiet > 0. && found.busy > 0. && (0. ..=1.).contains(&found.lost));
        assert!(here.expected().is_empty());
        near.close(0u32.into(), b"");
        assert!(here.measure(&near).await.unwrap_err().contains("ended"));
        Ok(())
    }
}
