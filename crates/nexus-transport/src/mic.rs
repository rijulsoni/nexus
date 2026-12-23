//! What the microphone of one computer hears, on another, over a session. It is one stream for as
//! long as the microphone is on: pieces of sound, each after its size in two bytes. Closing the
//! stream at the other end declines it.
use quinn::{Connection, ReadExactError, RecvStream, SendStream};
use std::time::Duration;
use tokio::{sync::mpsc, time::timeout};

/// How the streams begin that belong here.
pub const KIND: u8 = b'M';
/// A fifth of a second. The sender makes larger pieces smaller.
const LARGEST: usize = 48_000 * 2 / 5;
const SILENCE: Duration = Duration::from_secs(10);

/// A stream that began with `KIND`.
pub type Stream = RecvStream;

type Said<T> = Result<T, String>;
fn lost(_: impl std::fmt::Display) -> String {
    "the connection ended".into()
}

/// Send what the microphone hears until `sounds` ends. Fails with the reason when that is too
/// early.
pub async fn send(connection: &Connection, mut sounds: mpsc::Receiver<Said<Vec<u8>>>) -> Said<()> {
    let mut tx = timeout(SILENCE, connection.open_uni())
        .await
        .map_err(lost)?
        .map_err(lost)?;
    let closed = tx.stopped();
    let mut push = async |tx: &mut SendStream| -> Said<()> {
        // Why it cannot be written is known below.
        let stuck = |_| String::new();
        tx.write_all(&[KIND]).await.map_err(stuck)?;
        while let Some(sound) = sounds.recv().await {
            for piece in sound?.chunks(LARGEST) {
                let size = (piece.len() as u16).to_be_bytes();
                tx.write_all(&size).await.map_err(stuck)?;
                tx.write_all(piece).await.map_err(stuck)?;
            }
        }
        Ok(())
    };
    let result = tokio::select! {
        result = push(&mut tx) => result,
        _ = closed => Err(String::new()),
    };
    let _ = tx.finish();
    result.map_err(|reason| match connection.close_reason() {
        _ if !reason.is_empty() => reason,
        Some(_) => lost(""),
        None => "it was closed there".into(),
    })
}

/// The next piece. Absent once the microphone is off.
pub async fn read(rx: &mut RecvStream) -> Option<Vec<u8>> {
    let mut size = [0; 2];
    let whole = |result: Result<(), ReadExactError>| result.ok();
    whole(rx.read_exact(&mut size).await)?;
    let size = usize::from(u16::from_be_bytes(size));
    if size > LARGEST {
        return None;
    }
    let mut piece = vec![0; size];
    whole(rx.read_exact(&mut piece).await)?;
    Some(piece)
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
    async fn arrive(connection: &Connection) -> RecvStream {
        let mut rx = connection.accept_uni().await.unwrap();
        let mut kind = [0];
        rx.read_exact(&mut kind).await.unwrap();
        assert_eq!(kind[0], KIND);
        rx
    }

    #[tokio::test]
    async fn sound_arrives_whole_until_the_microphone_is_off() -> Result<()> {
        let (near, far, _ends) = two().await?;
        let (give, sounds) = mpsc::channel(4);
        let all: Vec<u8> = (0..50_000u32).map(|n| (n * 7) as u8).collect();
        let speak = async {
            for piece in [&all[..2], &all[2..3000], &all[3000..]] {
                give.send(Ok(piece.to_vec())).await.unwrap();
            }
            drop(give);
        };
        let hear = async {
            let mut rx = arrive(&far).await;
            let mut heard = Vec::new();
            while let Some(piece) = read(&mut rx).await {
                assert!(piece.len() <= LARGEST);
                heard.extend(piece);
            }
            heard
        };
        let (sent, heard, ()) = tokio::join!(send(&near, sounds), hear, speak);
        assert_eq!((sent, heard == all), (Ok(()), true));
        Ok(())
    }

    #[tokio::test]
    async fn the_sender_learns_why_it_ended() -> Result<()> {
        let (near, far, _ends) = two().await?;
        // Declined, while there is nothing to send.
        let (give, sounds) = mpsc::channel(4);
        give.send(Ok(vec![1, 2])).await?;
        let close = async { drop(arrive(&far).await) };
        let (sent, ()) = tokio::join!(send(&near, sounds), close);
        assert_eq!(sent, Err("it was closed there".into()));

        let (give, sounds) = mpsc::channel(4);
        give.send(Err("unplugged".into())).await?;
        assert_eq!(send(&near, sounds).await, Err("unplugged".into()));

        let (_give, sounds) = mpsc::channel(4);
        let close = async {
            let _rx = arrive(&far).await;
            far.close(0u32.into(), b"");
        };
        let (sent, ()) = tokio::join!(send(&near, sounds), close);
        assert_eq!(sent, Err(lost("")));
        Ok(())
    }
}
