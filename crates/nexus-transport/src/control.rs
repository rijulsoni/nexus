//! Keyboard and mouse sharing over an authenticated connection.
use super::{Error, Result};
use nexus_control::{
    wire::{Action, Answer, Motion, Request, MAX_FRAME},
    Event, Injector, Lease, Sender, Side,
};
use prost::Message;
pub use quinn::Connection;
use quinn::{RecvStream, SendStream};
use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{interval, timeout, MissedTickBehavior},
};

/// 2 added the way back over an edge.
const VERSION: u32 = 2;
const BEAT: Duration = Duration::from_millis(250);
/// How long keys can stay pressed after the controlling computer vanishes.
const SILENCE: Duration = Duration::from_millis(1500);
/// How long a person has to answer.
const DECISION: Duration = Duration::from_secs(60);

async fn read<M: Message + Default>(stream: &mut RecvStream) -> Result<M> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).await?;
    let size = u32::from_be_bytes(header) as usize;
    if size > MAX_FRAME {
        return Err(Error::other("control message is too long").into());
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).await?;
    Ok(M::decode(body.as_slice())?)
}

async fn write(stream: &mut SendStream, message: &impl Message) -> Result<()> {
    let mut frame = (message.encoded_len() as u32).to_be_bytes().to_vec();
    message.encode(&mut frame)?;
    stream.write_all(&frame).await?;
    Ok(())
}

/// Lets one computer at a time control this one.
#[derive(Clone, Default)]
pub struct Owner(Arc<Slot>);
#[derive(Default)]
struct Slot {
    taken: AtomicBool,
    leases: AtomicU64,
}
struct Claim(Owner);
impl Owner {
    fn claim(&self) -> Option<Claim> {
        let free = !self.0.taken.swap(true, Ordering::SeqCst);
        free.then(|| Claim(self.clone()))
    }
    fn next_lease(&self) -> u64 {
        self.0.leases.fetch_add(1, Ordering::SeqCst) + 1
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        self.0 .0.taken.store(false, Ordering::SeqCst);
    }
}

/// Where the pointer is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// The other user agreed, so the pointer is there.
    Granted,
    /// It came back over the edge at this height, from 0 to 1. Control goes on: after an
    /// `Event::Enter`, the pointer is on the other computer again.
    Back { height: f64 },
}

/// Control the computer at the other end until `events` closes. It lies on that `side` of this
/// one. `turn` runs once its user has agreed, and whenever the pointer comes back. Returns an
/// error with the reason when the other side refuses or stops it.
pub async fn drive(
    connection: &Connection,
    side: Side,
    mut events: mpsc::Receiver<Event>,
    mut turn: impl FnMut(Turn),
) -> Result<()> {
    // A version without control allows no second stream, and would leave this waiting.
    let (mut tx, mut rx) = timeout(SILENCE, connection.open_bi())
        .await
        .map_err(|_| Error::other("the other computer needs a newer version of NEXUS"))??;
    let request = Request {
        version: VERSION,
        back: side.opposite().number(),
    };
    write(&mut tx, &request).await?;
    // A little longer than the other side waits, so that its answer arrives.
    let answer: Answer = timeout(DECISION + SILENCE, read(&mut rx))
        .await
        .map_err(|_| Error::other("nobody answered on the other computer"))??;
    if answer.lease == 0 {
        return Err(Error::other(answer.reason).into());
    }
    // Whatever happened while waiting was not meant for the other computer.
    while events.try_recv().is_ok() {}
    turn(Turn::Granted);
    let mut sender = Sender::new(answer.lease);
    let mut beat = interval(BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (left, mut leaving) = mpsc::unbounded_channel();
    let over = follow(&mut rx, left);
    tokio::pin!(over);
    // The pointer is on this computer, so what happens here is not for the other one.
    let mut resting = false;
    loop {
        tokio::select! {
            reason = &mut over => return Err(Error::other(reason?).into()),
            Some(height) = leaving.recv() => {
                resting = true;
                sender.left();
                turn(Turn::Back { height });
            }
            _ = beat.tick() => write(&mut tx, &sender.beat()).await?,
            event = events.recv() => {
                let Some(mut event) = event else {
                    tx.finish()?;
                    // Wait until the other side has let go of everything.
                    let _ = timeout(SILENCE, over).await;
                    return Ok(());
                };
                if resting {
                    // Until then, only what was captured before this side knew.
                    if !matches!(event, Event::Enter { .. }) {
                        continue;
                    }
                    resting = false;
                }
                // Join movements that piled up, so that the pointer never lags behind.
                let mut moved = false;
                let rest = loop {
                    let Event::Move { x, y } = event else {
                        break Some(event);
                    };
                    sender.moved(x, y);
                    moved = true;
                    match events.try_recv() {
                        Ok(next) => event = next,
                        Err(_) => break None,
                    }
                };
                match rest.map(|event| sender.action(event)) {
                    // Carries the position too.
                    Some(Some(action)) => write(&mut tx, &action).await?,
                    _ if moved => {
                        let datagram = sender.motion().encode_to_vec().into();
                        if connection.send_datagram(datagram).is_err() {
                            write(&mut tx, &sender.beat()).await?;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Hands on where the pointer leaves the other computer. Returns the reason once control is over.
async fn follow(rx: &mut RecvStream, left: mpsc::UnboundedSender<f64>) -> Result<String> {
    loop {
        let answer: Answer = read(rx).await?;
        if answer.lease == 0 {
            return Ok(answer.reason);
        }
        let _ = left.send(answer.height.clamp(0., 1.));
    }
}

/// Wait for the other computer to ask for control, let the user decide with `approve`, and
/// carry its input out until it stops, goes silent, or `stop` completes. `allowed` is checked
/// all the time, and covers trust and the screen lock.
pub async fn host<I: Injector>(
    connection: &Connection,
    owner: &Owner,
    approve: impl Future<Output = bool>,
    allowed: impl Fn() -> bool,
    stop: impl Future<Output = ()>,
    injector: impl FnOnce() -> std::result::Result<I, String>,
) -> Result<()> {
    let (mut tx, mut rx) = connection.accept_bi().await?;
    let request: Request = timeout(SILENCE, read(&mut rx)).await??;
    let refuse = |reason: &str| Answer {
        lease: 0,
        reason: reason.to_owned(),
        height: 0.,
    };
    let ready = async {
        if request.version != VERSION {
            return Err("the computers run different versions of NEXUS".to_owned());
        }
        if !allowed() {
            return Err("the other computer does not allow control now".to_owned());
        }
        let turn = owner.claim().ok_or("someone else controls that computer")?;
        let agreed = tokio::select! {
            agreed = timeout(DECISION, approve) => agreed.unwrap_or(false),
            _ = connection.closed() => false,
            // The other side stopped waiting, so a late yes must not start anything.
            _ = tx.stopped() => false,
        };
        if !agreed || !allowed() {
            return Err("the other computer declined".to_owned());
        }
        Ok((turn, injector()?))
    };
    let (_turn, injector) = match ready.await {
        Ok(ready) => ready,
        Err(reason) => {
            if write(&mut tx, &refuse(&reason)).await.is_ok() && tx.finish().is_ok() {
                let _ = timeout(SILENCE, tx.stopped()).await;
            }
            return Err(Error::other(reason).into());
        }
    };
    let id = owner.next_lease();
    let way_back = Side::from_number(request.back);
    let lease = Mutex::new(Lease::new(id, injector).with_way_back(way_back));
    let lock =
        || -> MutexGuard<'_, Lease<I>> { lease.lock().unwrap_or_else(|error| error.into_inner()) };
    let granted = Answer {
        lease: id,
        reason: String::new(),
        height: 0.,
    };
    write(&mut tx, &granted).await?;

    let (left, mut leaving) = mpsc::unbounded_channel();
    let check_edge = |lease: &mut Lease<I>| {
        if let Some(height) = lease.take_leaving() {
            let _ = left.send(height);
        }
    };
    let tell = async {
        while let Some(height) = leaving.recv().await {
            let answer = Answer {
                height,
                ..granted.clone()
            };
            if write(&mut tx, &answer).await.is_err() {
                break;
            }
        }
        Ok(())
    };
    let actions = async {
        loop {
            match timeout(SILENCE, read::<Action>(&mut rx)).await {
                Err(_) => return Err("the controlling computer stopped answering".to_owned()),
                Ok(Ok(action)) => {
                    let mut lease = lock();
                    lease.apply(action)?;
                    check_edge(&mut lease);
                }
                // It finished, or left without a word. Either way control is over.
                Ok(Err(_)) => return Ok(()),
            }
        }
    };
    let motions = async {
        while let Ok(datagram) = connection.read_datagram().await {
            if let Ok(motion) = Motion::decode(datagram) {
                let mut lease = lock();
                lease.motion(motion)?;
                check_edge(&mut lease);
            }
        }
        Ok(())
    };
    let watch = async {
        let mut check = interval(BEAT);
        loop {
            check.tick().await;
            if !allowed() {
                return Err::<(), _>("the other computer no longer allows control".to_owned());
            }
        }
    };
    let result = tokio::select! {
        result = actions => result,
        result = motions => result,
        result = watch => result,
        result = tell => result,
        _ = stop => Err("control was stopped on the other computer".to_owned()),
    };
    // Before telling the other side, so that it never sees keys still held.
    lock().end();
    let reason = result.as_ref().err().cloned().unwrap_or_default();
    if write(&mut tx, &refuse(&reason)).await.is_ok() && tx.finish().is_ok() {
        let _ = timeout(SILENCE, tx.stopped()).await;
    }
    result.map_err(|reason| Error::other(reason).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client, server, Identity, ALPN};
    use nexus_control::{Button, Press};
    use quinn::Endpoint;
    use tokio::{sync::oneshot, task::JoinHandle, time::sleep};

    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<String>>>, Arc<AtomicBool>);
    impl Recorder {
        fn add(&self, entry: String) -> std::result::Result<(), String> {
            self.0.lock().unwrap().push(entry);
            Ok(())
        }
        fn log(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        async fn until(&self, last: &str) {
            for _ in 0..1000 {
                if self.log().last().is_some_and(|entry| entry == last) {
                    return;
                }
                sleep(Duration::from_millis(5)).await;
            }
            panic!("never saw {last}: {:?}", self.log());
        }
    }
    impl Injector for Recorder {
        fn motion(&mut self, x: f64, y: f64) -> std::result::Result<(), String> {
            self.add(format!("move {x} {y}"))
        }
        fn key(&mut self, usage: u32, press: Press) -> std::result::Result<(), String> {
            self.add(format!("key {usage} {press:?}"))
        }
        fn button(&mut self, button: Button, down: bool) -> std::result::Result<(), String> {
            self.add(format!("{button:?} {down}"))
        }
        fn wheel(&mut self, x: f64, y: f64) -> std::result::Result<(), String> {
            self.add(format!("wheel {x} {y}"))
        }
        fn edge(&mut self, side: Side) -> Option<f64> {
            assert_eq!(side, Side::Left);
            self.1.load(Ordering::SeqCst).then_some(0.75)
        }
        fn enter(&mut self, side: Side, height: f64) -> std::result::Result<(), String> {
            self.add(format!("enter {side:?} {height}"))
        }
    }

    struct Pair {
        near: Connection,
        far: Connection,
        _ends: [Endpoint; 2],
    }
    async fn pair() -> Result<Pair> {
        let (a, b) = (Identity::temporary()?, Identity::temporary()?);
        let (trust_a, trust_b) = (a.roots()?, b.roots()?);
        let local = ([127, 0, 0, 1], 0).into();
        let far_end = server(b, trust_a, local).await?;
        let near_end = client(a, trust_b, local, ALPN)?;
        let dialing = near_end.connect(far_end.local_addr()?, "localhost")?;
        let accepting = async { Ok::<_, crate::Error>(far_end.accept().await.unwrap().await?) };
        let (near, far) = tokio::join!(dialing, accepting);
        Ok(Pair {
            near: near?,
            far: far?,
            _ends: [near_end, far_end],
        })
    }

    struct Host {
        seen: Recorder,
        allowed: Arc<AtomicBool>,
        stop: Option<oneshot::Sender<()>>,
        answer: Option<oneshot::Sender<bool>>,
        task: JoinHandle<Result<()>>,
    }
    fn serve(far: &Connection, owner: &Owner) -> Host {
        let (seen, allowed) = (Recorder::default(), Arc::new(AtomicBool::new(true)));
        let (stop, stopped) = oneshot::channel::<()>();
        let (answer, answered) = oneshot::channel();
        let (far, owner) = (far.clone(), owner.clone());
        let (recorder, flag) = (seen.clone(), allowed.clone());
        let task = tokio::spawn(async move {
            let approve = async { answered.await.unwrap_or(false) };
            let stop = async {
                let _ = stopped.await;
            };
            let allowed = || flag.load(Ordering::SeqCst);
            host(&far, &owner, approve, allowed, stop, || Ok(recorder)).await
        });
        Host {
            seen,
            allowed,
            stop: Some(stop),
            answer: Some(answer),
            task,
        }
    }
    struct Guest {
        events: mpsc::Sender<Event>,
        granted: oneshot::Receiver<()>,
        back: mpsc::UnboundedReceiver<f64>,
        task: JoinHandle<Result<()>>,
    }
    fn control(near: &Connection) -> Guest {
        let (events, inbox) = mpsc::channel(1000);
        let (tell, granted) = oneshot::channel();
        let (came, back) = mpsc::unbounded_channel();
        let mut tell = Some(tell);
        let near = near.clone();
        let task = tokio::spawn(async move {
            drive(&near, Side::Right, inbox, |turn| match turn {
                Turn::Granted => tell.take().unwrap().send(()).unwrap(),
                Turn::Back { height } => came.send(height).unwrap(),
            })
            .await
        });
        Guest {
            events,
            granted,
            back,
            task,
        }
    }
    fn key(usage: u32, down: bool) -> Event {
        Event::Key { usage, down }
    }
    async fn reason(task: JoinHandle<Result<()>>) -> Result<String> {
        let result = timeout(Duration::from_secs(5), task).await??;
        Ok(result.expect_err("must end with a reason").to_string())
    }

    #[tokio::test]
    async fn nothing_happens_before_approval_and_everything_in_order_after() -> Result<()> {
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        let mut guest = control(&pair.near);
        guest.events.send(key(4, true)).await?;
        sleep(Duration::from_millis(100)).await;
        assert!(host.seen.log().is_empty() && guest.granted.try_recv().is_err());
        host.answer.take().unwrap().send(true).unwrap();
        guest.granted.await?;
        for _ in 0..500 {
            guest.events.send(Event::Move { x: 1., y: -1. }).await?;
        }
        let button = Button::Left;
        guest
            .events
            .send(Event::Button { button, down: true })
            .await?;
        guest.events.send(key(5, true)).await?;
        host.seen.until("key 5 Down").await;
        let log = host.seen.log();
        let moved = log.iter().filter_map(|entry| {
            let (x, y) = entry.strip_prefix("move ")?.split_once(' ')?;
            Some((x.parse::<f64>().unwrap(), y.parse::<f64>().unwrap()))
        });
        let sum = moved.fold((0., 0.), |sum, by| (sum.0 + by.0, sum.1 + by.1));
        assert_eq!(sum, (500., -500.));
        assert_eq!(log[log.len() - 2..], ["Left true", "key 5 Down"]);
        assert!(!log.iter().any(|entry| entry.starts_with("key 4")));
        // Closing the events ends control, and the other side has let go by then.
        drop(guest.events);
        timeout(Duration::from_secs(5), guest.task).await???;
        assert_eq!(host.seen.log()[log.len()..], ["key 5 Up", "Left false"]);
        timeout(Duration::from_secs(5), host.task).await???;
        Ok(())
    }

    #[tokio::test]
    async fn the_pointer_goes_back_and_forth_on_one_approval() -> Result<()> {
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        host.answer.take().unwrap().send(true).unwrap();
        let mut guest = control(&pair.near);
        (&mut guest.granted).await?;
        for round in 0..3 {
            host.seen.1.store(true, Ordering::SeqCst);
            let height = loop {
                guest.events.send(Event::Move { x: -20., y: 0. }).await?;
                tokio::select! {
                    height = guest.back.recv() => break height,
                    _ = sleep(Duration::from_millis(5)) => {}
                }
            };
            assert_eq!(height, Some(0.75));
            host.seen.1.store(false, Ordering::SeqCst);
            let before = host.seen.log().len();
            // Typed here, not there. Longer than a silent computer would keep control.
            guest.events.send(key(4, true)).await?;
            guest.events.send(key(4, false)).await?;
            if round == 0 {
                sleep(SILENCE + Duration::from_millis(300)).await;
            }
            guest.events.send(Event::Enter { height: 0.5 }).await?;
            guest.events.send(key(5, true)).await?;
            guest.events.send(key(5, false)).await?;
            host.seen.until("key 5 Up").await;
            let expected = ["enter Left 0.5", "key 5 Down", "key 5 Up"];
            assert_eq!(host.seen.log()[before..], expected);
        }
        host.stop.take().unwrap().send(()).unwrap();
        assert!(reason(guest.task).await?.contains("stopped"));
        reason(host.task).await?;
        Ok(())
    }

    #[tokio::test]
    async fn giving_up_withdraws_the_question() -> Result<()> {
        let (owner, pair) = (Owner::default(), pair().await?);
        let host = serve(&pair.far, &owner);
        let guest = control(&pair.near);
        sleep(Duration::from_millis(100)).await;
        guest.task.abort();
        assert!(reason(host.task).await?.contains("declined"));
        assert!(host.answer.unwrap().send(true).is_err());
        assert!(owner.claim().is_some());
        Ok(())
    }

    #[tokio::test]
    async fn refusals_reach_the_other_side_and_only_one_may_control() -> Result<()> {
        let owner = Owner::default();
        let (first, second) = (pair().await?, pair().await?);
        let mut host = serve(&first.far, &owner);
        host.answer.take().unwrap().send(false).unwrap();
        assert!(reason(control(&first.near).task)
            .await?
            .contains("declined"));
        reason(host.task).await?;

        let mut host = serve(&first.far, &owner);
        host.answer.take().unwrap().send(true).unwrap();
        let guest = control(&first.near);
        guest.granted.await?;
        let _busy = serve(&second.far, &owner);
        assert!(reason(control(&second.near).task)
            .await?
            .contains("someone else"));
        drop(guest.events);
        timeout(Duration::from_secs(5), host.task).await???;

        // Free again, but not for a computer that lost trust.
        let host = serve(&second.far, &owner);
        host.allowed.store(false, Ordering::SeqCst);
        assert!(reason(control(&second.near).task)
            .await?
            .contains("does not allow"));
        Ok(())
    }

    #[tokio::test]
    async fn keys_are_released_when_stopped_revoked_or_cut_off() -> Result<()> {
        for how in ["stop", "revoke", "close", "vanish"] {
            let owner = Owner::default();
            let pair = pair().await?;
            let mut host = serve(&pair.far, &owner);
            host.answer.take().unwrap().send(true).unwrap();
            let guest = control(&pair.near);
            guest.granted.await?;
            guest.events.send(key(0xE3, true)).await?;
            host.seen.until("key 227 Down").await;
            let expected = match how {
                "stop" => {
                    host.stop.take().unwrap().send(()).unwrap();
                    "stopped"
                }
                "revoke" => {
                    host.allowed.store(false, Ordering::SeqCst);
                    "no longer allows"
                }
                "close" => {
                    pair.near.close(0u32.into(), b"");
                    ""
                }
                _ => {
                    guest.task.abort();
                    ""
                }
            };
            host.seen.until("key 227 Up").await;
            if !expected.is_empty() {
                let reason = reason(guest.task).await?;
                assert!(reason.contains(expected), "{how}: {reason}");
            }
            let _ = timeout(Duration::from_secs(5), host.task).await??;
            assert!(owner.claim().is_some(), "{how} left the computer taken");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_silent_computer_loses_control() -> Result<()> {
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        host.answer.take().unwrap().send(true).unwrap();
        // Connected and well behaved, except that it never sends a beat.
        let (mut tx, mut rx) = pair.near.open_bi().await?;
        let request = Request {
            version: VERSION,
            back: 0,
        };
        write(&mut tx, &request).await?;
        let lease = read::<Answer>(&mut rx).await?.lease;
        let press = Sender::new(lease).action(key(4, true)).unwrap();
        write(&mut tx, &press).await?;
        host.seen.until("key 4 Down").await;
        let start = std::time::Instant::now();
        host.seen.until("key 4 Up").await;
        assert!(start.elapsed() < SILENCE + Duration::from_millis(500));
        assert!(read::<Answer>(&mut rx)
            .await?
            .reason
            .contains("stopped answering"));
        assert!(reason(host.task).await?.contains("stopped answering"));
        Ok(())
    }
}
