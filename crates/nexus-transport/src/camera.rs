//! The camera of one computer, shown on another, over a session. Each picture is a stream of its
//! own, and a stream without one says that the camera is off. The other side can decline it the same
//! way. Only a few are on their way at a
//! time, so a slow network leaves pictures out instead of showing them late.
use nexus_control::Frame;
use quinn::{Connection, RecvStream};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, Semaphore},
    time::timeout,
};

/// How the streams begin that belong here.
pub const KIND: u8 = b'C';
/// How many pictures may be on their way.
const AHEAD: usize = 3;
const LARGEST: usize = 4 * 1024 * 1024;
const SILENCE: Duration = Duration::from_secs(10);
/// Instead of a picture, of which the first byte is 0 or 1.
const DECLINED: u8 = 2;

/// A stream that began with `KIND`.
pub type Stream = RecvStream;

type Said<T> = Result<T, String>;
fn lost(_: impl std::fmt::Display) -> String {
    "the connection ended".into()
}

/// Send what the camera sees until `frames` ends. Fails with the reason when that is too early.
pub async fn send(connection: &Connection, mut frames: mpsc::Receiver<Said<Frame>>) -> Said<()> {
    let room = Arc::new(Semaphore::new(AHEAD));
    let push = async |frame: Option<Frame>| -> Said<()> {
        let turn = timeout(SILENCE, room.clone().acquire_owned());
        let turn = turn.await.map_err(lost)?.map_err(lost)?;
        let mut tx = timeout(SILENCE, connection.open_uni())
            .await
            .map_err(lost)?
            .map_err(lost)?;
        // The keyboard and the screen go first.
        let _ = tx.set_priority(-1);
        let mut message = vec![KIND];
        if let Some(frame) = frame {
            message.push(frame.key.into());
            message.extend(frame.data);
        }
        tokio::spawn(async move {
            let _ = tx.write_all(&message).await;
            let _ = tx.finish();
            let _ = timeout(SILENCE, tx.stopped()).await;
            drop(turn);
        });
        Ok(())
    };
    let work = async {
        while let Some(frame) = frames.recv().await {
            match frame {
                Ok(frame) => push(Some(frame)).await?,
                Err(reason) => {
                    push(None).await?;
                    return Err(reason);
                }
            }
        }
        push(None).await?;
        // Until all of it is there.
        let all = timeout(SILENCE, room.acquire_many(AHEAD as u32)).await;
        all.map_err(lost)?.map_err(lost).map(drop)
    };
    tokio::select! {
        result = work => result,
        _ = connection.closed() => Err(lost("")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Arrived {
    Picture(Frame),
    /// The camera is off.
    Over,
    /// The other side does not want to see the camera of this computer.
    Declined,
}

/// Read a stream that began with `KIND`. These have to be read one after another, because each
/// picture builds on the one before.
pub async fn read(mut rx: RecvStream) -> Option<Arrived> {
    let message = timeout(SILENCE, rx.read_to_end(LARGEST + 1)).await.ok()?;
    match message.ok()?.split_first() {
        None => Some(Arrived::Over),
        Some((&DECLINED, _)) => Some(Arrived::Declined),
        Some((key, data)) => Some(Arrived::Picture(Frame {
            key: *key == 1,
            data: data.to_vec(),
        })),
    }
}

/// Tell the other side that nobody wants to see its camera.
pub async fn decline(connection: &Connection) {
    if let Ok(Ok(mut tx)) = timeout(SILENCE, connection.open_uni()).await {
        let _ = tx.write_all(&[KIND, DECLINED]).await;
        let _ = tx.finish();
        let _ = timeout(SILENCE, tx.stopped()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity, Result};

    async fn two() -> Result<(Connection, Connection, [quinn::Endpoint; 2])> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { far_end.accept().await.unwrap().await };
        let (near, far) = tokio::join!(dialing, accepting);
        Ok((near?, far?, [near_end, far_end]))
    }
    fn frame(number: usize) -> Frame {
        Frame {
            key: number.is_multiple_of(10),
            data: vec![number as u8; 1 + number * 700],
        }
    }
    async fn next(connection: &Connection) -> RecvStream {
        let mut rx = connection.accept_uni().await.unwrap();
        let mut kind = [0];
        rx.read_exact(&mut kind).await.unwrap();
        assert_eq!(kind[0], KIND);
        rx
    }

    #[tokio::test]
    async fn pictures_arrive_in_order_until_the_camera_is_off() -> Result<()> {
        let (near, far, _ends) = two().await?;
        let (give, frames) = mpsc::channel(1);
        let taking = async {
            for number in 0..50 {
                give.send(Ok(frame(number))).await.unwrap();
            }
            drop(give);
        };
        let seeing = async {
            for number in 0..50 {
                let wanted = Some(Arrived::Picture(frame(number)));
                assert_eq!(read(next(&far).await).await, wanted);
            }
            assert_eq!(read(next(&far).await).await, Some(Arrived::Over));
        };
        let (sent, _, _) = tokio::join!(send(&near, frames), taking, seeing);
        Ok(sent?)
    }

    #[tokio::test]
    async fn no_and_a_broken_camera_are_told() -> Result<()> {
        let (near, far, _ends) = two().await?;
        let seeing = async { read(next(&near).await).await };
        let (_, seen) = tokio::join!(decline(&far), seeing);
        assert_eq!(seen, Some(Arrived::Declined));

        let (give, frames) = mpsc::channel(1);
        give.send(Err("no camera".into())).await?;
        let seeing = async { read(next(&far).await).await };
        let (sent, seen) = tokio::join!(send(&near, frames), seeing);
        assert_eq!((sent, seen), (Err("no camera".into()), Some(Arrived::Over)));
        Ok(())
    }

    #[tokio::test]
    async fn a_side_that_takes_nothing_holds_the_camera_back() -> Result<()> {
        let (near, _far, _ends) = two().await?;
        let (give, frames) = mpsc::channel(1);
        let sending = tokio::spawn(async move { send(&near, frames).await });
        let mut taken = 0;
        while timeout(Duration::from_millis(200), give.send(Ok(frame(1))))
            .await
            .is_ok()
        {
            taken += 1;
            assert!(taken < 20);
        }
        sending.abort();
        Ok(())
    }
}
