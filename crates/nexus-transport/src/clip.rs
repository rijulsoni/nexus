//! Copied text and pictures between computers, over a session. Each message is a stream of its own, one at
//! a time, so they arrive in order. A side sends them only after the other said that it shares.
use super::{about, browse, camera, mic, same, speed, transfer, Error, Result};
use prost::{Message, Oneof};
use quinn::{Connection, RecvStream};
use std::{
    collections::{hash_map::RandomState, BTreeMap},
    hash::BuildHasher,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

/// The longest text that is shared, in bytes.
pub const LONGEST: usize = 1024 * 1024;
/// The largest picture that is shared, in bytes of PNG.
pub const LARGEST_PICTURE: usize = 32 * 1024 * 1024;
/// Room for what surrounds them.
const EXTRA: usize = 64;
const STEP: Duration = Duration::from_secs(30);
/// For a picture, which takes longer on a slow network.
const PICTURE_STEP: Duration = Duration::from_secs(120);

#[derive(Clone, PartialEq, Message)]
struct Wire {
    #[prost(oneof = "Clip", tags = "1, 2, 3")]
    clip: Option<Clip>,
}

#[derive(Clone, PartialEq, Oneof)]
enum Clip {
    /// Whether this side takes and gives copied text from now on.
    #[prost(bool, tag = "1")]
    Sharing(bool),
    #[prost(string, tag = "2")]
    Text(String),
    /// As PNG.
    #[prost(bytes = "vec", tag = "3")]
    Picture(Vec<u8>),
}
impl Clip {
    fn is_good(&self) -> bool {
        match self {
            Self::Sharing(_) => true,
            Self::Text(text) => text.len() <= LONGEST,
            Self::Picture(png) => png.len() <= LARGEST_PICTURE,
        }
    }
}

/// What was copied on another computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copied {
    Text(String),
    /// As PNG, not checked.
    Picture(Vec<u8>),
}

/// Completes once the other side has the message.
async fn send(connection: &Connection, clip: Clip) -> Result<()> {
    if !clip.is_good() {
        return Err(Error::other("this is too long").into());
    }
    let picture = matches!(clip, Clip::Picture(_));
    let body = Wire { clip: Some(clip) }.encode_to_vec();
    timeout(if picture { PICTURE_STEP } else { STEP }, async {
        // A version that does not know this allows no such stream, and leaves this waiting.
        let mut tx = connection.open_uni().await?;
        if picture {
            // The keyboard and the screen go first.
            let _ = tx.set_priority(-1);
        }
        tx.write_all(&body).await?;
        tx.finish()?;
        tx.stopped().await?;
        Ok(())
    })
    .await?
}

enum Got {
    Clip(Clip),
    /// A stream that has nothing to do with copied text, and its first byte.
    Other(u8, RecvStream),
}

/// The next message. After an error the connection may still be good.
async fn receive(connection: &Connection) -> Result<Got> {
    let mut rx = connection.accept_uni().await?;
    let mut first = [0];
    timeout(STEP, rx.read_exact(&mut first)).await??;
    // Messages here begin with the number of a field, which is none of these.
    let others = [
        transfer::KINDS,
        browse::KINDS,
        same::KINDS,
        speed::KINDS,
        [camera::KIND, mic::KIND],
        [about::KIND, about::BATTERY],
    ];
    if others.as_flattened().contains(&first[0]) {
        return Ok(Got::Other(first[0], rx));
    }
    let rest = timeout(PICTURE_STEP, rx.read_to_end(LARGEST_PICTURE + EXTRA)).await??;
    let clip = Wire::decode([&first, rest.as_slice()].concat().as_slice())?.clip;
    clip.filter(Clip::is_good)
        .map(Got::Clip)
        .ok_or_else(|| Error::other("unknown message").into())
}

/// Whether this computer shares, and what it copied last. Every connection follows it.
#[derive(Clone, Default)]
pub struct Sharing(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// What every connection should pass on. Only the latest copy counts.
    news: watch::Sender<News>,
}

#[derive(Default)]
struct State {
    /// Marks the text that just came in, so that it is not sent back. Not the text itself.
    arrived: Option<u64>,
    hasher: RandomState,
    /// Connections whose other side shares, by their number.
    partners: BTreeMap<usize, String>,
}

#[derive(Clone, Default)]
struct News {
    on: bool,
    /// Counts copies, so that a connection notices a new one.
    number: u64,
    clip: Option<Arc<Clip>>,
}

impl Sharing {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
    pub fn is_on(&self) -> bool {
        self.0.news.borrow().on
    }
    /// Either way, whatever was copied before is forgotten.
    pub fn set(&self, on: bool) {
        self.state().arrived = None;
        self.0.news.send_modify(|news| {
            news.on = on;
            news.clip = None;
        });
    }
    /// Connected computers that share too.
    pub fn partners(&self) -> Vec<String> {
        let mut peers: Vec<_> = self.state().partners.values().cloned().collect();
        peers.sort();
        peers.dedup();
        peers
    }
    /// The clipboard here changed to `text`. Passed on, unless it is what just came in.
    pub fn copied(&self, text: &str) {
        if text.is_empty() || text.len() > LONGEST {
            return;
        }
        let came_in = {
            let mut state = self.state();
            state.arrived.take() == Some(state.hasher.hash_one(text))
        };
        if came_in {
            return;
        }
        self.pass_on(Clip::Text(text.into()));
    }
    /// The same for a picture. The caller leaves out what just came in.
    pub fn copied_picture(&self, png: Vec<u8>) {
        if !png.is_empty() && png.len() <= LARGEST_PICTURE {
            self.pass_on(Clip::Picture(png));
        }
    }
    fn pass_on(&self, clip: Clip) {
        self.0.news.send_if_modified(|news| {
            if news.on {
                news.number += 1;
                news.clip = Some(Arc::new(clip));
            }
            news.on
        });
    }

    /// Share with the computer at the other end until it disconnects. `allowed` covers trust
    /// and the screen lock, and `write` puts something on the clipboard here. Files come in the same
    /// way, so `other` gets the streams that are not for the clipboard.
    pub async fn run(
        &self,
        peer: &str,
        connection: &Connection,
        allowed: impl Fn() -> bool,
        write: impl Fn(Copied),
        other: impl Fn(u8, RecvStream),
    ) {
        /// Forgets the partner however this ends.
        struct Leave<'a>(&'a Sharing, usize);
        impl Drop for Leave<'_> {
            fn drop(&mut self) {
                self.0.state().partners.remove(&self.1);
            }
        }
        let number = connection.stable_id();
        let _leave = Leave(self, number);
        // Whether the other side shares, as far as it said.
        let willing = AtomicBool::new(false);
        let give = async {
            let mut news = self.0.news.subscribe();
            let (mut told, mut given) = (false, news.borrow().number);
            loop {
                let now = news.borrow_and_update().clone();
                if now.on != told && send(connection, Clip::Sharing(now.on)).await.is_ok() {
                    told = now.on;
                }
                if now.number != given {
                    given = now.number;
                    let wanted = now.on && willing.load(Ordering::SeqCst) && allowed();
                    if let (true, Some(clip)) = (wanted, now.clip) {
                        let _ = send(connection, clip.as_ref().clone()).await;
                    }
                }
                if news.changed().await.is_err() {
                    return;
                }
            }
        };
        let take = async {
            loop {
                match receive(connection).await {
                    Ok(Got::Other(kind, stream)) => other(kind, stream),
                    Ok(Got::Clip(Clip::Sharing(on))) => {
                        willing.store(on, Ordering::SeqCst);
                        let mut state = self.state();
                        if on {
                            state.partners.insert(number, peer.to_owned());
                        } else {
                            state.partners.remove(&number);
                        }
                    }
                    Ok(Got::Clip(Clip::Text(text))) => {
                        // Windows ends copied text at a zero.
                        let text = text.replace('\0', "");
                        if text.is_empty() || !self.is_on() || !allowed() {
                            continue;
                        }
                        {
                            // Before it is written, so that `copied` knows it by then.
                            let mut state = self.state();
                            state.arrived = Some(state.hasher.hash_one(&text));
                        }
                        write(Copied::Text(text));
                    }
                    Ok(Got::Clip(Clip::Picture(png))) => {
                        if !png.is_empty() && self.is_on() && allowed() {
                            write(Copied::Picture(png));
                        }
                    }
                    Err(_) if connection.close_reason().is_some() => return,
                    Err(_) => {}
                }
            }
        };
        tokio::select! {
            _ = give => {}
            _ = take => {}
            _ = connection.closed() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, session, Identity};

    type Failure = Box<dyn std::error::Error + Send + Sync>;

    async fn pair() -> Result<(Connection, Connection, [quinn::Endpoint; 2])> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, session::ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { Ok::<_, Failure>(far_end.accept().await.unwrap().await?) };
        let (near, far) = tokio::join!(dialing, accepting);
        Ok((near?, far?, [near_end, far_end]))
    }

    /// One computer: its clipboard is a list of what was written to it.
    #[derive(Clone, Default)]
    struct Computer {
        sharing: Sharing,
        written: Arc<Mutex<Vec<String>>>,
        locked: Arc<AtomicBool>,
    }
    impl Computer {
        fn join(&self, connection: &Connection) {
            let (me, connection) = (self.clone(), connection.clone());
            tokio::spawn(async move {
                let write = |copied| {
                    let text = match copied {
                        Copied::Text(text) => text,
                        Copied::Picture(png) => {
                            let text = format!("picture of {} bytes", png.len());
                            return me.written.lock().unwrap().push(text);
                        }
                    };
                    me.written.lock().unwrap().push(text.clone());
                    // The watcher sees every change, also those made by NEXUS.
                    me.sharing.copied(&text);
                };
                let allowed = || !me.locked.load(Ordering::SeqCst);
                me.sharing
                    .run("peer", &connection, allowed, write, |_, _| {})
                    .await;
            });
        }
        async fn has(&self, expected: &[&str]) {
            for _ in 0..200 {
                if *self.written.lock().unwrap() == expected {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // Long enough for anything unwanted to arrive too.
            tokio::time::sleep(Duration::from_millis(60)).await;
            assert_eq!(*self.written.lock().unwrap(), expected);
        }
        async fn partners(&self, count: usize) {
            for _ in 0..200 {
                if self.sharing.partners().len() == count {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("partners: {:?}", self.sharing.partners());
        }
    }

    #[tokio::test]
    async fn computers_say_what_they_are_and_strange_streams_do_no_harm() -> Result<()> {
        use about::About;
        use nexus_control::habits::System;
        let (near, far, _ends) = pair().await?;
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let sharing = Sharing::default();
        sharing.set(true);
        let work = tokio::spawn(async move {
            let other = |kind, stream| tell.send((kind, stream)).unwrap();
            sharing.run("peer", &far, || true, |_| {}, other).await;
        });
        // What a version that does not know a kind makes of it.
        let mut strange = near.open_uni().await?;
        strange.write_all(&[0x57, 0, 0, 0, 9, 1]).await?;
        strange.finish()?;
        let about = About {
            version: 12,
            system: Some(System::Windows),
        };
        let card = [0xa8, 1, 2, 3, 4, 5];
        about::tell(&near, about, &[card, [0xff; 6]]).await?;
        let (kind, mut stream) = told.recv().await.unwrap();
        assert_eq!(kind, about::KIND);
        assert_eq!(about::read(&mut stream).await, Some((about, vec![card])));
        assert!(about.compared().is_gt() && About::here().compared().is_eq());
        let mut short = near.open_uni().await?;
        short.write_all(&[about::KIND, 0]).await?;
        short.finish()?;
        let (_, mut stream) = told.recv().await.unwrap();
        assert_eq!(about::read(&mut stream).await, None);

        let half = about::Battery {
            percent: 50,
            plugged: true,
        };
        about::tell_battery(&near, half).await?;
        let mut wrong = near.open_uni().await?;
        wrong.write_all(&[about::BATTERY, 101, 0]).await?;
        wrong.finish()?;
        for wanted in [Some(half), None] {
            let (kind, mut stream) = told.recv().await.unwrap();
            assert_eq!(kind, about::BATTERY);
            assert_eq!(about::read_battery(&mut stream).await, wanted);
        }
        near.close(0u32.into(), b"");
        work.await?;
        Ok(())
    }

    #[tokio::test]
    async fn text_is_shared_only_while_both_want_it_and_never_comes_back() -> Result<()> {
        let (near, far, _ends) = pair().await?;
        let (a, b) = (Computer::default(), Computer::default());
        a.join(&near);
        b.join(&far);
        a.sharing.copied("nobody shares");
        a.sharing.set(true);
        b.partners(1).await;
        a.sharing.copied("only one shares");
        b.sharing.set(true);
        a.partners(1).await;
        b.has(&[]).await;

        a.sharing.copied("one");
        b.has(&["one"]).await;
        b.sharing.copied("two");
        a.has(&["two"]).await;
        // Copied again on purpose, on either side.
        a.sharing.copied("two");
        b.has(&["one", "two"]).await;
        a.sharing.copied(&"x".repeat(LONGEST + 1));
        a.has(&["two"]).await;

        // A locked computer neither takes nor gives.
        b.locked.store(true, Ordering::SeqCst);
        a.sharing.copied_picture(vec![1; 5]);
        a.sharing.copied("while locked");
        b.sharing.copied("from the locked one");
        b.has(&["one", "two"]).await;
        a.has(&["two"]).await;
        b.locked.store(false, Ordering::SeqCst);

        b.sharing.set(false);
        a.partners(0).await;
        a.sharing.copied("switched off there");
        b.sharing.copied("switched off here");
        b.sharing.set(true);
        a.partners(1).await;
        // What was copied in between does not follow.
        b.has(&["one", "two"]).await;
        a.has(&["two"]).await;
        a.sharing.copied_picture(vec![1; LARGEST_PICTURE + 1]);
        a.sharing.copied_picture(vec![1; 3_000_000]);
        b.has(&["one", "two", "picture of 3000000 bytes"]).await;
        near.close(0u32.into(), b"");
        a.partners(0).await;
        b.partners(0).await;
        Ok(())
    }

    #[tokio::test]
    async fn text_goes_both_ways_in_order_and_within_bounds() -> Result<()> {
        let (near, far, _ends) = pair().await?;
        for (from, to) in [(&near, &far), (&far, &near)] {
            let sent = [
                Clip::Sharing(true),
                Clip::Text("नमक 👋".into()),
                Clip::Text("x".repeat(LONGEST)),
                Clip::Text(String::new()),
                Clip::Picture(vec![7; LARGEST_PICTURE]),
                Clip::Sharing(false),
            ];
            let sending = async {
                for clip in sent.clone() {
                    send(from, clip).await?;
                }
                Ok::<_, Failure>(())
            };
            let receiving = async {
                for clip in &sent {
                    assert!(matches!(receive(to).await?, Got::Clip(got) if got == *clip));
                }
                Ok::<_, Failure>(())
            };
            tokio::try_join!(sending, receiving)?;
            assert!(send(from, Clip::Text("x".repeat(LONGEST + 1)))
                .await
                .is_err());

            // Too much, or nonsense, is refused without harming the connection.
            let long = Clip::Text("x".repeat(LONGEST + 1));
            let long = Wire { clip: Some(long) }.encode_to_vec();
            let large = vec![0; LARGEST_PICTURE + EXTRA + 1];
            for bad in [large, long, vec![0xFF; 10], vec![]] {
                let push = async {
                    let mut tx = from.open_uni().await?;
                    let _ = tx.write_all(&bad).await;
                    let _ = tx.finish();
                    let _ = tx.stopped().await;
                    Ok::<_, Failure>(())
                };
                let (pushed, received) = tokio::join!(push, receive(to));
                pushed?;
                assert!(received.is_err());
            }
            let (sent, received) = tokio::join!(send(from, Clip::Sharing(true)), receive(to));
            sent?;
            assert!(matches!(received?, Got::Clip(Clip::Sharing(true))));
        }
        Ok(())
    }
}
