//! Keyboard and mouse sharing over an authenticated connection.
use super::{Error, Result};
use nexus_control::{
    habits::{Habits, System},
    wire::{action::What, Action, Answer, Motion, Request, MAX_FRAME},
    Event, Frame, Injector, Lease, Sender, Side,
};
use nexus_core::pace::Pace;
use prost::Message;
pub use quinn::Connection;
use quinn::{RecvStream, SendStream};
use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, watch},
    time::{interval, timeout, MissedTickBehavior},
};

/// 2 added the way back over an edge, 3 the screen, 4 the word that a picture was taken, and 5
/// the room that the viewer has for it, 6 the choice of a display, 7 the top and bottom edges,
/// 8 the quality of the screen, 9 that its sound is not wanted,
/// 10 a second display at the same time.
pub(crate) const VERSION: u32 = 10;
/// How many pictures may be on their way. More would pile up at a viewer that is too slow, and
/// it would show what happened long ago. Fewer would wait for a distant one.
const UNTAKEN: usize = 4;
/// What the viewer writes: that it has taken a picture, or before its new width, height,
/// display, quality, and 1 if it wants no sound.
const TAKEN: u8 = 1;
const ROOM: u8 = 2;
/// Instead of the 0 or 1 of a picture, in the other direction.
const SOUND: u8 = 2;
/// Where the pointer is on that display, for one who only watches: two bytes for how far to the
/// right it is, of 65,535, and two for how far down. Nothing if it is elsewhere.
const POINTER: u8 = 3;
/// How often that is looked at.
const POINTER_BEAT: Duration = Duration::from_millis(20);
/// Far more than one picture takes.
const LARGEST_FRAME: usize = 8 * 1024 * 1024;
const BEAT: Duration = Duration::from_millis(250);
/// How long keys can stay pressed after the controlling computer vanishes.
const SILENCE: Duration = Duration::from_millis(1500);
/// Reasons that pass: the network was gone for a moment, or control only just ended.
pub const WENT_SILENT: &str = "the controlling computer stopped answering";
pub const BUSY: &str = "someone else controls that computer";
/// The reason when someone at that computer ended it.
pub const STOPPED: &str = "control was stopped on the other computer";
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

/// How the other computer is used.
#[derive(Clone, Debug)]
pub enum Way {
    /// With the keyboard and mouse alone. It stands on that side of this one.
    Beside(Side),
    /// From anywhere, by looking at its screen. The width and height, in pixels, are those that
    /// it can be shown with. They may change.
    Screen(watch::Receiver<View>),
}

/// What `drive` reports.
#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    /// The other user agreed, so the pointer is there.
    Granted,
    /// Whether the other user lets this computer only see the screen, so that input is left out.
    /// It may change, also after an `Event::Ask`, and comes again if the answer to that is no.
    Watching(bool),
    /// The other computer knows `Event::Letter`, which would end control with an earlier version.
    Letters,
    /// So many displays can be seen there, and whether it can add an `EXTRA` one. Only when its
    /// screen is shown.
    Displays(u32, bool),
    /// It came back over the edge at this height, from 0 to 1. Control goes on: after an
    /// `Event::Enter`, the pointer is on the other computer again.
    Back { height: f64 },
    /// The next piece of its screen. Only a few come until some are reported as taken.
    Picture(Frame, Taken),
    /// What it plays meanwhile: 48,000 times a second two bytes for the left and two for the
    /// right, the low one first. Silence is left out.
    Sound(Vec<u8>),
    /// Where the pointer of the other computer is on the display that is shown, as in `POINTER`.
    /// Only when watching.
    Pointer(Vec<u8>),
}

/// What comes over the stream of the screen.
enum Piece {
    Picture(Frame),
    Sound(Vec<u8>),
    Pointer(Vec<u8>),
}
impl Piece {
    fn turn(self, tell: &Taken) -> Turn {
        match self {
            Self::Picture(frame) => Turn::Picture(frame, tell.clone()),
            Self::Sound(sound) => Turn::Sound(sound),
            Self::Pointer(place) => Turn::Pointer(place),
        }
    }
}

/// The width and height in pixels that the viewer has, and the number of the display it wants,
/// beginning with 0 for the main one.
pub type Room = (u16, u16, u8);
/// The number of a display that the other computer adds for the viewer, in the size of its room. It
/// is gone once another one is wanted.
pub const EXTRA: u8 = u8::MAX;

/// What the viewer wants the screen to be like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Auto,
    /// Clear on a slow connection too, where it moves less smoothly instead.
    Sharp,
    /// Little data, for a connection that costs money.
    Saver,
}
impl Quality {
    /// Unknown ones are `Auto`.
    pub fn from_number(number: u8) -> Self {
        match number {
            1 => Self::Sharp,
            2 => Self::Saver,
            _ => Self::Auto,
        }
    }
    /// The share of the usual data for the pictures, when the network carries `carried`. More than
    /// the usual changes nothing that can be seen, and with half of it text is still clear.
    fn share(self, carried: f32) -> f32 {
        match self {
            Self::Auto => carried,
            Self::Sharp => carried.max(0.5),
            Self::Saver => (carried * 0.25).max(0.05),
        }
    }
}
/// The longer side of the picture at most, to save data.
const SMALL: u32 = 1600;

/// How the viewer looks at the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub room: Room,
    pub quality: Quality,
    /// Nobody hears the sound, so it need not be sent.
    pub quiet: bool,
}
impl View {
    /// The room that the picture is made for.
    fn wanted(self) -> Room {
        let (width, height, display) = self.room;
        let longer = u32::from(width.max(height));
        if self.quality != Quality::Saver || longer <= SMALL {
            return self.room;
        }
        let less = |side: u16| (u32::from(side) * SMALL / longer) as u16;
        (less(width), less(height), display)
    }
}

/// Reports that a picture was dealt with, so that the other computer sends another.
#[derive(Clone, Debug)]
pub struct Taken(mpsc::UnboundedSender<()>);
impl Taken {
    pub fn tell(&self) {
        let _ = self.0.send(());
    }
}
impl PartialEq for Taken {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

/// Control the computer at the other end until `events` closes. `turn` runs once its user has
/// agreed, and whenever the pointer comes back or a picture arrives. Returns an error with the
/// reason when the other side refuses or stops it.
pub async fn drive(
    connection: &Connection,
    way: Way,
    mut events: mpsc::Receiver<Event>,
    mut turn: impl FnMut(Turn),
) -> Result<()> {
    // A version without control allows no second stream, and would leave this waiting.
    let (mut tx, mut rx) = timeout(SILENCE, connection.open_bi())
        .await
        .map_err(|_| Error::other("the other computer needs a newer version of NEXUS"))??;
    let request = Request {
        version: VERSION,
        back: match &way {
            Way::Beside(side) => side.opposite().number(),
            Way::Screen(_) => 0,
        },
        screen: matches!(way, Way::Screen(_)),
        system: System::here().map_or(0, System::number),
        sound: matches!(way, Way::Screen(_)),
        pointer: matches!(way, Way::Screen(_)),
        changes: matches!(way, Way::Screen(_)),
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
    if answer.letters {
        turn(Turn::Letters);
    }
    if matches!(way, Way::Screen(_)) {
        if answer.watching {
            turn(Turn::Watching(true));
        }
        turn(Turn::Displays(answer.displays, answer.extra));
    }
    let mut watching = answer.watching;
    let mut sender = Sender::new(answer.lease);
    let mut beat = interval(BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (left, mut leaving) = mpsc::unbounded_channel();
    let over = follow(&mut rx, left);
    // One waits while one is shown. The rest waits at the other end, or is left out there.
    let (show, mut pictures) = mpsc::channel(1);
    let (tell, taken) = mpsc::unbounded_channel();
    let tell = Taken(tell);
    let watch = async {
        match way {
            Way::Beside(_) => std::future::pending().await,
            Way::Screen(view) => look(connection, show, taken, view).await,
        }
    };
    tokio::pin!(watch);
    tokio::pin!(over);
    // The pointer is on this computer, so what happens here is not for the other one.
    let mut resting = false;
    loop {
        tokio::select! {
            reason = &mut over => return Err(Error::other(reason?).into()),
            result = &mut watch => {
                // Control may be over too, and then its reason says more.
                if let Ok(reason) = timeout(BEAT, &mut over).await {
                    return Err(Error::other(reason?).into());
                }
                return Err(result.err().unwrap_or_else(|| {
                    Error::other("the other computer stopped showing its screen").into()
                }));
            }
            Some(piece) = pictures.recv() => turn(piece.turn(&tell)),
            Some(answer) = leaving.recv() => {
                sender.left();
                if answer.changed {
                    watching = answer.watching;
                    turn(Turn::Watching(watching));
                    turn(Turn::Displays(answer.displays, answer.extra));
                    continue;
                }
                resting = true;
                turn(Turn::Back { height: answer.height.clamp(0., 1.) });
            }
            _ = beat.tick() => write(&mut tx, &sender.beat()).await?,
            event = events.recv() => {
                let Some(mut event) = event else {
                    tx.finish()?;
                    // Wait until the other side has let go of everything.
                    let _ = timeout(SILENCE, over).await;
                    return Ok(());
                };
                if watching != (event == Event::Ask) {
                    continue;
                }
                if resting {
                    // Until then, only what was captured before this side knew.
                    if !matches!(event, Event::Enter { .. }) {
                        continue;
                    }
                    resting = false;
                }
                // Of several places only the last one matters.
                while let Event::Point { display, x, y } = event {
                    let Ok(next) = events.try_recv() else { break };
                    if !matches!(next, Event::Point { .. }) {
                        write(&mut tx, &sender.place(display, x, y)).await?;
                    }
                    event = next;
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

/// Hands on where the pointer leaves the other computer, and what this one may do there. Returns
/// the reason once control is over.
async fn follow(rx: &mut RecvStream, left: mpsc::UnboundedSender<Answer>) -> Result<String> {
    loop {
        let answer: Answer = read(rx).await?;
        if answer.lease == 0 {
            return Ok(answer.reason);
        }
        let _ = left.send(answer);
    }
}

/// Gets one more display of the computer whose screen `drive` shows, until dropped. Only one at a
/// time. It has no sound, and `drive` carries what is done there.
pub async fn look_too(
    connection: &Connection,
    view: watch::Receiver<View>,
    mut give: impl FnMut(Turn),
) -> Result<()> {
    let (show, mut pictures) = mpsc::channel(1);
    let (tell, taken) = mpsc::unbounded_channel();
    let tell = Taken(tell);
    let watch = look(connection, show, taken, view);
    tokio::pin!(watch);
    loop {
        tokio::select! {
            result = &mut watch => return result,
            Some(piece) = pictures.recv() => give(piece.turn(&tell)),
        }
    }
}

/// Gets the screen of the other computer.
async fn look(
    connection: &Connection,
    show: mpsc::Sender<Piece>,
    mut taken: mpsc::UnboundedReceiver<()>,
    mut view: watch::Receiver<View>,
) -> Result<()> {
    let (mut tx, mut rx) = timeout(SILENCE, connection.open_bi()).await??;
    // Only what the page here has not dealt with. The other side counts more, never less.
    let waiting = AtomicUsize::new(0);
    // The other side only learns of the stream when something arrives on it.
    view.mark_changed();
    let report = async {
        loop {
            tokio::select! {
                Ok(()) = view.changed() => {
                    let View { room, quality, quiet } = *view.borrow_and_update();
                    let (width, height, display) = room;
                    let ([a, b], [c, d]) = (width.to_be_bytes(), height.to_be_bytes());
                    let message = [ROOM, a, b, c, d, display, quality as u8, quiet.into()];
                    tx.write_all(&message).await?;
                }
                Some(()) = taken.recv() => {
                    waiting.fetch_sub(1, Ordering::SeqCst);
                    tx.write_all(&[TAKEN]).await?;
                }
                else => return Ok(()),
            }
        }
    };
    tokio::select! {
        result = receive(&mut rx, show, &waiting) => result,
        result = report => result,
    }
}

async fn receive(
    rx: &mut RecvStream,
    show: mpsc::Sender<Piece>,
    waiting: &AtomicUsize,
) -> Result<()> {
    loop {
        let mut header = [0; 5];
        rx.read_exact(&mut header).await?;
        let [key, size @ ..] = header;
        let size = u32::from_be_bytes(size) as usize;
        if size > LARGEST_FRAME {
            return Err(Error::other("a picture is too large").into());
        }
        // Otherwise it could fill the memory here.
        if !matches!(key, SOUND | POINTER) && waiting.fetch_add(1, Ordering::SeqCst) >= UNTAKEN {
            return Err(Error::other("too many pictures came at once").into());
        }
        let mut data = vec![0; size];
        rx.read_exact(&mut data).await?;
        let piece = match key {
            SOUND => Piece::Sound(data),
            POINTER => Piece::Pointer(data),
            key => Piece::Picture(Frame {
                key: key == 1,
                data,
            }),
        };
        if show.send(piece).await.is_err() {
            return Ok(());
        }
    }
}

/// The screen of this computer as video, or the reason why there is no more of it. `resize` is
/// told how many pixels the viewer has and which display it wants, and `quality` which share of
/// the usual data the pictures may take. Both are dropped once nobody watches any more.
pub struct Pictures {
    pub frames: mpsc::Receiver<std::result::Result<Frame, String>>,
    pub resize: Box<dyn Fn(Room) + Send + Sync>,
    pub displays: u32,
    /// Whether `EXTRA` can be asked for.
    pub extra: bool,
    pub quality: Box<dyn Fn(f32) + Send + Sync>,
    /// What this computer plays, as in `Turn::Sound`. Whoever fills it must leave out what finds
    /// no room, so that it is never late.
    pub sound: mpsc::Receiver<Vec<u8>>,
    /// Where the pointer is on the display with this number, both from 0 to 1.
    pub pointer: Box<dyn Fn(u8) -> Option<(f64, f64)> + Send + Sync>,
}

/// How many pictures were taken, and how the viewer looks at it, if that changed. Leaves what is incomplete.
/// Absent for anything else.
fn understand(said: &mut Vec<u8>) -> Option<(usize, Option<View>)> {
    let (mut taken, mut view, mut at) = (0, None, 0);
    loop {
        match said[at..] {
            [TAKEN, ..] => {
                taken += 1;
                at += 1;
            }
            [ROOM, a, b, c, d, display, quality, quiet, ..] => {
                let (width, height) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
                view = Some(View {
                    room: (width, height, display),
                    quality: Quality::from_number(quality),
                    quiet: quiet != 0,
                });
                at += 8;
            }
            [] | [ROOM, ..] => break,
            _ => return None,
        }
    }
    said.drain(..at);
    Some((taken, view))
}

fn gone() -> String {
    "the screen could not be sent".into()
}

/// Sends the screen of this computer, and another display while the viewer wants one. Returns only
/// when the first is not possible any more.
async fn show(
    connection: &Connection,
    pictures: Pictures,
    sound: bool,
    pointer: Option<&AtomicBool>,
    screen: &impl Fn() -> std::result::Result<Pictures, String>,
) -> std::result::Result<(), String> {
    let opened = timeout(SILENCE, connection.accept_bi()).await;
    let stream = opened
        .map_err(|_| "nobody looked at the screen".to_owned())?
        .map_err(|_| "the screen could not be sent".to_owned())?;
    let more = async {
        while let Ok(stream) = connection.accept_bi().await {
            // Without it the first one goes on. The viewer sees that the stream ends.
            if let Ok(pictures) = screen() {
                let _ = send(stream, pictures, false, pointer).await;
            }
        }
        std::future::pending().await
    };
    tokio::select! {
        result = send(stream, pictures, sound, pointer) => result,
        result = more => result,
    }
}

async fn send(
    (mut tx, mut rx): (SendStream, RecvStream),
    mut pictures: Pictures,
    sound: bool,
    pointer: Option<&AtomicBool>,
) -> std::result::Result<(), String> {
    let mut untaken: usize = 0;
    let mut pace = Pace::new(Instant::now());
    // What the network carries, and what the viewer wants of that.
    let (mut carried, mut quality) = (1., Quality::Auto);
    let (mut quiet, mut room) = (false, None);
    let mut said = Vec::new();
    let mut more = [0; 64];
    let mut beat = interval(POINTER_BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut told = Vec::new();
    loop {
        let frame = tokio::select! {
            count = rx.read(&mut more) => {
                said.extend(&more[..count.ok().flatten().ok_or_else(gone)?]);
                let (taken, view) = understand(&mut said).ok_or("the viewer sent nonsense")?;
                untaken = untaken.saturating_sub(taken);
                let before = quality.share(carried);
                carried = pace.shown(taken, Instant::now()).unwrap_or(carried);
                if let Some(view) = view {
                    (quality, quiet) = (view.quality, view.quiet);
                    let wanted = view.wanted();
                    if room.replace(wanted) != Some(wanted) {
                        (pictures.resize)(wanted);
                    }
                }
                let share = quality.share(carried);
                if share != before {
                    (pictures.quality)(share);
                }
                continue;
            }
            Some(sound) = pictures.sound.recv(), if sound => {
                // Taken all the same, or it would be old once it is wanted again.
                if !quiet {
                    write_piece(&mut tx, SOUND, &sound).await?;
                }
                continue;
            }
            _ = beat.tick(), if pointer.is_some() && room.is_some() => {
                let (_, _, display) = room.unwrap_or_default();
                let part = |at: f64| ((at.clamp(0., 1.) * 65535.) as u16).to_be_bytes();
                // One who uses this computer has it already.
                let wanted = pointer.is_some_and(|watching| watching.load(Ordering::SeqCst));
                // One who watches is shown the first display instead of an extra one.
                let display = if display == EXTRA { 0 } else { display };
                let place = wanted.then(|| (pictures.pointer)(display)).flatten();
                let place = place.map_or(Vec::new(), |(x, y)| [part(x), part(y)].concat());
                if told != place {
                    write_piece(&mut tx, POINTER, &place).await?;
                    told = place;
                }
                continue;
            }
            // Meanwhile the encoder waits, and leaves out what is no longer new.
            frame = pictures.frames.recv(), if untaken < UNTAKEN => frame,
        };
        let Some(frame) = frame else { break };
        untaken += 1;
        let frame = frame.map_err(|reason| format!("the screen cannot be shown: {reason}"))?;
        pace.sent(Instant::now());
        write_piece(&mut tx, frame.key.into(), &frame.data).await?;
    }
    Err("the screen is not shown any more".into())
}

async fn write_piece(
    tx: &mut SendStream,
    kind: u8,
    data: &[u8],
) -> std::result::Result<(), String> {
    let mut header = [kind, 0, 0, 0, 0];
    header[1..].copy_from_slice(&(data.len() as u32).to_be_bytes());
    tx.write_all(&header).await.map_err(|_| gone())?;
    tx.write_all(data).await.map_err(|_| gone())
}

/// What the other computer asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    pub screen: bool,
}

/// What the user lets the other computer do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leave {
    #[default]
    Nothing,
    /// See the screen, if it asked for that, but neither use this computer nor add a display.
    Watch,
    Control,
}

/// What can happen while the other computer is here.
pub struct Meanwhile<S, A> {
    /// Ends it, and says why.
    pub stop: S,
    /// It only watches and would like to do more. The answer comes over `leave`.
    pub asks: A,
    /// What it may do from now on, once that changes or a wish is refused. It only counts for one
    /// who sees the screen.
    pub leave: watch::Receiver<Leave>,
}

/// Wait for the other computer to ask for control, let the user decide with `approve`, and
/// carry its input out until it stops, goes silent, or `stop` completes and says why. `allowed` is checked
/// all the time, and covers trust and the screen lock.
pub async fn host<I: Injector>(
    connection: &Connection,
    owner: &Owner,
    approve: impl AsyncFnOnce(Wish) -> Leave,
    allowed: impl Fn() -> bool,
    meanwhile: Meanwhile<impl Future<Output = String>, impl Fn()>,
    injector: impl FnOnce() -> std::result::Result<I, String>,
    screen: impl Fn() -> std::result::Result<Pictures, String>,
) -> Result<()> {
    let Meanwhile {
        stop,
        asks,
        mut leave,
    } = meanwhile;
    let (mut tx, mut rx) = connection.accept_bi().await?;
    let request: Request = timeout(SILENCE, read(&mut rx)).await??;
    let refuse = |reason: &str| Answer {
        lease: 0,
        reason: reason.to_owned(),
        height: 0.,
        displays: 0,
        extra: false,
        watching: false,
        changed: false,
        letters: false,
    };
    let watching = Arc::new(AtomicBool::new(false));
    let screen = || {
        let mut pictures = screen()?;
        let (resize, watching) = (pictures.resize, watching.clone());
        pictures.resize = Box::new(move |(width, height, display)| {
            let none = display == EXTRA && watching.load(Ordering::SeqCst);
            resize((width, height, if none { 0 } else { display }));
        });
        Ok(pictures)
    };
    let ready = async {
        if request.version != VERSION {
            return Err("the computers run different versions of NEXUS".to_owned());
        }
        if !allowed() {
            return Err("the other computer does not allow control now".to_owned());
        }
        let turn = owner.claim().ok_or(BUSY)?;
        let agreed: Leave = tokio::select! {
            agreed = timeout(DECISION, approve(Wish { screen: request.screen })) => agreed.unwrap_or_default(),
            _ = connection.closed() => Leave::Nothing,
            // The other side stopped waiting, so a late yes must not start anything.
            _ = tx.stopped() => Leave::Nothing,
        };
        let only = agreed == Leave::Watch;
        let agreed = agreed == Leave::Control || only && request.screen;
        if !agreed || !allowed() {
            return Err("the other computer declined".to_owned());
        }
        watching.store(only, Ordering::SeqCst);
        // First, because it is the one that can fail.
        let pictures = request.screen.then(&screen).transpose()?;
        Ok((turn, injector()?, pictures))
    };
    let (_turn, injector, pictures) = match ready.await {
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
    let injector = Habits::new(
        injector,
        System::from_number(request.system),
        System::here(),
    );
    let mut lease = Lease::new(id, injector).with_way_back(way_back);
    lease.mute(watching.load(Ordering::SeqCst));
    let lease = Mutex::new(lease);
    let lock = || -> MutexGuard<'_, Lease<Habits<I>>> {
        lease.lock().unwrap_or_else(|error| error.into_inner())
    };
    let extra = pictures.as_ref().is_some_and(|pictures| pictures.extra);
    let shown = pictures.is_some();
    let granted = Answer {
        lease: id,
        reason: String::new(),
        height: 0.,
        displays: pictures.as_ref().map_or(0, |pictures| pictures.displays),
        extra: extra && !watching.load(Ordering::SeqCst),
        watching: watching.load(Ordering::SeqCst),
        changed: false,
        letters: true,
    };
    write(&mut tx, &granted).await?;

    let (left, mut leaving) = mpsc::unbounded_channel();
    let check_edge = |lease: &mut Lease<Habits<I>>| {
        if let Some(height) = lease.take_leaving() {
            let _ = left.send(height);
        }
    };
    let tell = async {
        loop {
            let answer = tokio::select! {
                Some(height) = leaving.recv() => Answer {
                    height,
                    ..granted.clone()
                },
                Ok(()) = leave.changed(), if shown => {
                    let only = *leave.borrow_and_update() != Leave::Control;
                    watching.store(only, Ordering::SeqCst);
                    // Before the other side is told, so that it never sees keys still held.
                    lock().mute(only);
                    if !request.changes {
                        continue;
                    }
                    Answer {
                        watching: only,
                        extra: extra && !only,
                        changed: true,
                        ..granted.clone()
                    }
                }
                else => break,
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
                Err(_) => return Err(WENT_SILENT.to_owned()),
                Ok(Ok(action)) => {
                    let wish = matches!(action.what, Some(What::Ask(_)));
                    {
                        let mut lease = lock();
                        lease.apply(action)?;
                        check_edge(&mut lease);
                    }
                    if wish && watching.load(Ordering::SeqCst) {
                        asks();
                    }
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
    let showing = async {
        match pictures {
            Some(pictures) => {
                let pointer = request.pointer.then_some(&*watching);
                show(connection, pictures, request.sound, pointer, &screen).await
            }
            None => std::future::pending().await,
        }
    };
    let result = tokio::select! {
        result = showing => result,
        result = actions => result,
        result = motions => result,
        result = watch => result,
        result = tell => result,
        why = stop => Err(why),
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
        fn letter(&mut self, letter: char) -> std::result::Result<(), String> {
            self.add(format!("letter {letter}"))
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
        fn point(&mut self, display: u8, x: f64, y: f64) -> std::result::Result<(), String> {
            self.add(format!("point {display}: {x} {y}"))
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
        leave: watch::Sender<Leave>,
        asked: Arc<AtomicUsize>,
        answer: Option<oneshot::Sender<Leave>>,
        task: JoinHandle<Result<()>>,
    }
    /// For a test that shows one display.
    fn once(
        screen: impl FnOnce() -> std::result::Result<Pictures, String> + Send,
    ) -> impl Fn() -> std::result::Result<Pictures, String> + Send + Sync {
        let screen = Mutex::new(Some(screen));
        move || {
            let screen = screen.lock().unwrap().take();
            screen.map_or(Err("shown already".into()), |screen| screen())
        }
    }
    fn serve(far: &Connection, owner: &Owner) -> Host {
        serve_screen(far, owner, || Err("no screen".into()))
    }
    fn serve_screen(
        far: &Connection,
        owner: &Owner,
        screen: impl Fn() -> std::result::Result<Pictures, String> + Send + Sync + 'static,
    ) -> Host {
        let (seen, allowed) = (Recorder::default(), Arc::new(AtomicBool::new(true)));
        let (stop, stopped) = oneshot::channel::<()>();
        let (leave, changed) = watch::channel(Leave::Nothing);
        let asked = Arc::new(AtomicUsize::new(0));
        let asks = asked.clone();
        let (answer, answered) = oneshot::channel();
        let (far, owner) = (far.clone(), owner.clone());
        let (recorder, flag) = (seen.clone(), allowed.clone());
        let task = tokio::spawn(async move {
            let approve = async |_| answered.await.unwrap_or_default();
            let stop = async {
                let _ = stopped.await;
                STOPPED.to_owned()
            };
            let meanwhile = Meanwhile {
                stop,
                asks: || {
                    let _ = asks.fetch_add(1, Ordering::SeqCst);
                },
                leave: changed,
            };
            let allowed = || flag.load(Ordering::SeqCst);
            host(
                &far,
                &owner,
                approve,
                allowed,
                meanwhile,
                || Ok(recorder),
                screen,
            )
            .await
        });
        Host {
            seen,
            allowed,
            stop: Some(stop),
            leave,
            asked,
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
            drive(&near, Way::Beside(Side::Right), inbox, |turn| match turn {
                Turn::Granted => tell.take().unwrap().send(()).unwrap(),
                Turn::Letters => {}
                Turn::Back { height } => came.send(height).unwrap(),
                Turn::Watching(_)
                | Turn::Displays(..)
                | Turn::Picture(..)
                | Turn::Sound(_)
                | Turn::Pointer(_) => {
                    panic!("nobody asked for pictures")
                }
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
        host.answer.take().unwrap().send(Leave::Control).unwrap();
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
        host.answer.take().unwrap().send(Leave::Control).unwrap();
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

    fn auto(room: Room) -> View {
        View {
            room,
            quality: Quality::Auto,
            quiet: false,
        }
    }

    fn picture(size: usize, key: bool) -> Frame {
        Frame {
            key,
            data: vec![7; size],
        }
    }

    #[tokio::test]
    async fn the_screen_is_seen_and_used_after_approval_and_ends_with_control() -> Result<()> {
        let pair = pair().await?;
        let (tell, asked_for) = oneshot::channel();
        let mut host = serve_screen(
            &pair.far,
            &Owner::default(),
            once(move || {
                let (give, frames) = mpsc::channel(1);
                let (resize, rooms) = mpsc::unbounded_channel();
                let (play, sound) = mpsc::channel(1);
                let (better, shares) = mpsc::unbounded_channel();
                let _ = tell.send((give, rooms, play, shares));
                Ok(Pictures {
                    frames,
                    resize: Box::new(move |room| resize.send(room).unwrap()),
                    displays: 2,
                    extra: true,
                    quality: Box::new(move |share| better.send(share).unwrap()),
                    sound,
                    pointer: Box::new(|_| None),
                })
            }),
        );
        let (events, inbox) = mpsc::channel(1000);
        let (seen, mut shown) = mpsc::unbounded_channel();
        let (window, room) = watch::channel(auto((1920, 1080, 0)));
        let near = pair.near.clone();
        let guest = tokio::spawn(async move {
            drive(&near, Way::Screen(room), inbox, |turn| {
                seen.send(turn).unwrap()
            })
            .await
        });
        sleep(Duration::from_millis(100)).await;
        // Nothing of the screen is even captured before the yes.
        assert!(shown.try_recv().is_err());
        host.answer.take().unwrap().send(Leave::Control).unwrap();
        assert_eq!(shown.recv().await, Some(Turn::Granted));
        assert_eq!(shown.recv().await, Some(Turn::Letters));
        let (give, mut rooms, play, mut shares) = asked_for.await?;
        assert_eq!(rooms.recv().await, Some((1920, 1080, 0)));
        assert_eq!(shown.recv().await, Some(Turn::Displays(2, true)));
        window.send(auto((2560, 258, 1)))?;
        assert_eq!(rooms.recv().await, Some((2560, 258, 1)));
        // Nothing changed for the encoder until now.
        for (quality, room, share) in [
            (Quality::Saver, (1600, 161, 1), 0.25),
            (Quality::Sharp, (2560, 258, 1), 1.),
            (Quality::Saver, (1600, 161, 1), 0.25),
            (Quality::Auto, (2560, 258, 1), 1.),
        ] {
            window.send(View {
                room: (2560, 258, 1),
                quality,
                quiet: false,
            })?;
            assert_eq!(rooms.recv().await, Some(room));
            assert_eq!(shares.recv().await, Some(share));
        }
        // Larger than what may be on its way at once.
        for frame in [
            picture(900_000, true),
            picture(10, false),
            picture(0, false),
        ] {
            give.send(Ok(frame.clone())).await?;
            let Some(Turn::Picture(got, taken)) = shown.recv().await else {
                panic!("no picture");
            };
            assert_eq!(got, frame);
            taken.tell();
        }
        // A viewer that takes nothing gets a few, and then the newest once it does.
        let mut late = None;
        let mut sent = 0;
        while let Ok(result) =
            timeout(Duration::from_millis(200), give.send(Ok(picture(1, false)))).await
        {
            result?;
            sent += 1;
            assert!(sent < 10, "nothing holds the pictures back");
        }
        for _ in 0..UNTAKEN {
            let Some(Turn::Picture(_, taken)) = shown.recv().await else {
                panic!("no picture");
            };
            late = Some(taken);
        }
        assert!(timeout(Duration::from_millis(100), shown.recv())
            .await
            .is_err());
        // Sound does not wait for that.
        play.send(vec![1, 2, 3, 4]).await?;
        assert_eq!(shown.recv().await, Some(Turn::Sound(vec![1, 2, 3, 4])));
        // Muted here, it stays there, and none of that comes later.
        let mut view = auto((2560, 258, 1));
        view.quiet = true;
        window.send(view)?;
        sleep(Duration::from_millis(100)).await;
        play.send(vec![5; 4]).await?;
        play.send(vec![6; 4]).await?;
        sleep(Duration::from_millis(100)).await;
        view.quiet = false;
        window.send(view)?;
        sleep(Duration::from_millis(100)).await;
        play.send(vec![7; 4]).await?;
        assert_eq!(shown.recv().await, Some(Turn::Sound(vec![7; 4])));
        late.unwrap().tell();
        assert!(matches!(shown.recv().await, Some(Turn::Picture(..))));
        events.send(Event::Letter('é')).await?;
        host.seen.until("letter é").await;
        for step in 1..=100 {
            let x = f64::from(step) / 100.;
            let display = 1;
            events.send(Event::Point { display, x, y: 0.5 }).await?;
        }
        let button = Button::Left;
        events.send(Event::Button { button, down: true }).await?;
        host.seen.until("Left true").await;
        let log = host.seen.log();
        assert_eq!(log[log.len() - 2..], ["point 1: 1 0.5", "Left true"]);
        drop(events);
        timeout(Duration::from_secs(5), guest).await???;
        timeout(Duration::from_secs(5), host.task).await???;
        assert_eq!(host.seen.log().last().unwrap(), "Left false");
        assert!(rooms.recv().await.is_none() && give.is_closed());
        Ok(())
    }

    #[tokio::test]
    async fn one_who_only_watches_sees_the_pointer_and_does_nothing() -> Result<()> {
        let pair = pair().await?;
        let (tell, mut opened) = mpsc::unbounded_channel();
        let mut host = serve_screen(&pair.far, &Owner::default(), move || {
            let (give, frames) = mpsc::channel(1);
            let (resize, rooms) = mpsc::unbounded_channel();
            tell.send((give, rooms)).unwrap();
            Ok(Pictures {
                frames,
                resize: Box::new(move |room| resize.send(room).unwrap()),
                displays: 2,
                extra: true,
                quality: Box::new(|_| {}),
                sound: mpsc::channel(1).1,
                pointer: Box::new(|display| (display == 0).then_some((1., 0.))),
            })
        });
        let (events, inbox) = mpsc::channel(10);
        let (seen, mut shown) = mpsc::unbounded_channel();
        let (window, room) = watch::channel(auto((1920, 1080, 0)));
        let near = pair.near.clone();
        let guest = tokio::spawn(async move {
            drive(&near, Way::Screen(room), inbox, |turn| {
                let _ = seen.send(turn);
            })
            .await
        });
        host.answer.take().unwrap().send(Leave::Watch).unwrap();
        assert_eq!(shown.recv().await, Some(Turn::Granted));
        assert_eq!(shown.recv().await, Some(Turn::Letters));
        assert_eq!(shown.recv().await, Some(Turn::Watching(true)));
        assert_eq!(shown.recv().await, Some(Turn::Displays(2, false)));
        let (_give, mut rooms) = opened.recv().await.unwrap();
        assert_eq!(rooms.recv().await, Some((1920, 1080, 0)));
        let corner = Turn::Pointer(vec![255, 255, 0, 0]);
        assert_eq!(shown.recv().await, Some(corner.clone()));
        window.send(auto((1920, 1080, 1)))?;
        assert_eq!(rooms.recv().await, Some((1920, 1080, 1)));
        assert_eq!(shown.recv().await, Some(Turn::Pointer(Vec::new())));
        // A display cannot be added from there.
        window.send(auto((1920, 1080, EXTRA)))?;
        assert_eq!(rooms.recv().await, Some((1920, 1080, 0)));
        assert_eq!(shown.recv().await, Some(corner));
        events.send(key(4, true)).await?;
        // Also not by a program that sends input all the same.
        let mut sender = Sender::new(1);
        sender.moved(5., 5.);
        let motion = sender.motion().encode_to_vec().into();
        pair.near.send_datagram(motion)?;
        sleep(SILENCE + BEAT).await;
        assert!(host.seen.log().is_empty() && !guest.is_finished());

        // It asks, and is refused first.
        events.send(Event::Ask).await?;
        for _ in 0..100 {
            if host.asked.load(Ordering::SeqCst) == 1 {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(host.asked.load(Ordering::SeqCst), 1);
        host.leave.send(Leave::Watch)?;
        assert_eq!(shown.recv().await, Some(Turn::Watching(true)));
        assert_eq!(shown.recv().await, Some(Turn::Displays(2, false)));
        host.leave.send(Leave::Control)?;
        let mut news = Vec::new();
        for _ in 0..3 {
            news.push(shown.recv().await.unwrap());
        }
        for expected in [
            Turn::Watching(false),
            Turn::Displays(2, true),
            Turn::Pointer(Vec::new()),
        ] {
            assert!(news.contains(&expected), "{news:?}");
        }
        events.send(key(5, true)).await?;
        host.seen.until("key 5 Down").await;
        // Nobody has to ask for what they have.
        events.send(Event::Ask).await?;
        // Taken back, with a key still held.
        host.leave.send(Leave::Watch)?;
        host.seen.until("key 5 Up").await;
        while shown.recv().await != Some(Turn::Watching(true)) {}
        let log = host.seen.log();
        events.send(key(6, true)).await?;
        sleep(BEAT).await;
        assert_eq!(host.seen.log(), log);
        assert_eq!(host.asked.load(Ordering::SeqCst), 1);
        drop(events);
        timeout(Duration::from_secs(5), guest).await???;
        timeout(Duration::from_secs(5), host.task).await???;
        assert_eq!(host.seen.log(), log);
        Ok(())
    }

    #[tokio::test]
    async fn watching_is_no_answer_to_one_who_wants_no_screen() -> Result<()> {
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        let guest = control(&pair.near);
        host.answer.take().unwrap().send(Leave::Watch).unwrap();
        assert!(reason(guest.task).await?.contains("declined"));
        Ok(())
    }

    #[tokio::test]
    async fn a_second_display_comes_and_goes_while_the_first_goes_on() -> Result<()> {
        let pair = pair().await?;
        let (tell, mut opened) = mpsc::unbounded_channel();
        let mut host = serve_screen(&pair.far, &Owner::default(), move || {
            let (give, frames) = mpsc::channel(1);
            let (resize, rooms) = mpsc::unbounded_channel();
            let (play, sound) = mpsc::channel(1);
            tell.send((give, rooms, play)).unwrap();
            Ok(Pictures {
                frames,
                resize: Box::new(move |room| {
                    let _ = resize.send(room);
                }),
                displays: 2,
                extra: false,
                quality: Box::new(|_| {}),
                sound,
                pointer: Box::new(|_| None),
            })
        });
        host.answer.take().unwrap().send(Leave::Control).unwrap();
        let (events, inbox) = mpsc::channel(10);
        let (seen, mut shown) = mpsc::unbounded_channel();
        let (_window, room) = watch::channel(auto((1920, 1080, 0)));
        let near = pair.near.clone();
        let guest = tokio::spawn(async move {
            drive(&near, Way::Screen(room), inbox, |turn| {
                let _ = seen.send(turn);
            })
            .await
        });
        let (first, mut rooms, _play) = opened.recv().await.unwrap();
        assert_eq!(rooms.recv().await, Some((1920, 1080, 0)));
        // The word that it was allowed, that it can type, and the displays.
        for _ in 0..3 {
            shown.recv().await.unwrap();
        }

        for turn in 0..2 {
            let (_window, room) = watch::channel(auto((800, 600, 1)));
            let (more, mut seen_too) = mpsc::unbounded_channel();
            let near = pair.near.clone();
            let look = tokio::spawn(async move {
                look_too(&near, room, |turn| {
                    if let Turn::Picture(frame, taken) = turn {
                        taken.tell();
                        let _ = more.send(frame);
                    }
                })
                .await
            });
            let (second, mut rooms, play) = opened.recv().await.unwrap();
            assert_eq!(rooms.recv().await, Some((800, 600, 1)));
            // Its sound would be heard twice.
            play.send(vec![1; 4]).await?;
            // More than may be on its way when none is taken.
            for size in 1..10 {
                second.send(Ok(picture(size, size == 1))).await?;
                assert_eq!(seen_too.recv().await, Some(picture(size, size == 1)));
            }
            // Each display has its own pictures.
            first.send(Ok(picture(100, true))).await?;
            let Some(Turn::Picture(got, taken)) = shown.recv().await else {
                panic!("no picture");
            };
            assert_eq!(got, picture(100, true));
            taken.tell();
            if turn == 0 {
                look.abort();
            } else {
                // What ends one display there leaves the other alone.
                second.send(Err("it was unplugged".into())).await?;
                assert!(timeout(Duration::from_secs(5), look).await??.is_err());
            }
            timeout(Duration::from_secs(5), second.closed()).await?;
            for (display, x) in [(1, 0.25), (0, 0.75)] {
                events.send(Event::Point { display, x, y: 0.5 }).await?;
                host.seen.until(&format!("point {display}: {x} 0.5")).await;
            }
        }
        drop(events);
        timeout(Duration::from_secs(5), guest).await???;
        timeout(Duration::from_secs(5), host.task).await???;
        assert!(first.is_closed());
        Ok(())
    }

    #[tokio::test]
    async fn a_computer_that_floods_the_viewer_is_left() -> Result<()> {
        let pair = pair().await?;
        let (show, mut shown) = mpsc::channel(100);
        let (_tell, taken) = mpsc::unbounded_channel();
        let (_window, room) = watch::channel(auto((800, 600, 0)));
        let flood = async {
            let (mut tx, _rx) = pair.far.accept_bi().await?;
            for _ in 0..20 {
                // It may be closed before the last one.
                let _ = write_piece(&mut tx, 0, &[7; 10]).await;
            }
            std::future::pending::<Result<()>>().await
        };
        let result = tokio::select! {
            result = timeout(Duration::from_secs(5), look(&pair.near, show, taken, room)) => result?,
            result = flood => return result,
        };
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("too many pictures"));
        let mut count = 0;
        while shown.try_recv().is_ok() {
            count += 1;
        }
        assert_eq!(count, UNTAKEN);
        Ok(())
    }

    #[test]
    fn a_slow_network_blurs_only_what_may_be_blurred() {
        for (quality, fast, slow) in [
            (Quality::Auto, 1., 0.1),
            (Quality::Sharp, 1., 0.5),
            (Quality::Saver, 0.25, 0.05),
        ] {
            assert_eq!((quality.share(1.), quality.share(0.1)), (fast, slow));
            assert_eq!(Quality::from_number(quality as u8), quality);
        }
        // An upright phone or window keeps its shape.
        let quality = Quality::Saver;
        let room = (1000, 2000, 3);
        let small = |room| {
            let quiet = false;
            View {
                room,
                quality,
                quiet,
            }
            .wanted()
        };
        assert_eq!(small(room), (800, 1600, 3));
        let room = (800, 600, 0);
        assert_eq!(small(room), room);
    }

    #[test]
    fn nonsense_from_a_viewer_is_refused_or_waits() {
        let mut state = 1u32;
        for _ in 0..20_000 {
            let mut said = Vec::new();
            for _ in 0..state >> 8 & 31 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Mostly small values, among which the known ones are.
                said.push((state >> 16) as u8 >> (state >> 28 & 7));
            }
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let size = said.len();
            if let Some((taken, _)) = understand(&mut said) {
                // What is left is the beginning of one message, so that it cannot pile up.
                assert!(taken <= size && said.len() < 8);
            }
        }
    }

    #[test]
    fn what_the_viewer_says_may_arrive_in_pieces() {
        let mut said = vec![TAKEN, ROOM, 7, 128, 4];
        assert_eq!(understand(&mut said), Some((1, None)));
        said.extend([56, 1]);
        assert_eq!(understand(&mut said), Some((0, None)));
        said.extend([2, 1, TAKEN, TAKEN]);
        let view = View {
            room: (1920, 1080, 1),
            quality: Quality::Saver,
            quiet: true,
        };
        assert_eq!(understand(&mut said), Some((2, Some(view))));
        assert!(said.is_empty());
        assert_eq!(understand(&mut vec![TAKEN, 9]), None);
    }

    #[tokio::test]
    async fn a_screen_that_cannot_be_shown_says_why() -> Result<()> {
        for later in [false, true] {
            let pair = pair().await?;
            let mut host = serve_screen(&pair.far, &Owner::default(), move || {
                let (give, frames) = mpsc::channel(1);
                give.try_send(Err("the display is off".into())).unwrap();
                let resize = Box::new(|_| {});
                if later {
                    Ok(Pictures {
                        frames,
                        resize,
                        displays: 1,
                        extra: false,
                        quality: Box::new(|_| {}),
                        sound: mpsc::channel(1).1,
                        pointer: Box::new(|_| None),
                    })
                } else {
                    Err("only a Mac can show its screen yet".into())
                }
            });
            host.answer.take().unwrap().send(Leave::Control).unwrap();
            let (_events, inbox) = mpsc::channel(1);
            let near = pair.near.clone();
            let room = watch::channel(auto((800, 600, 0))).1;
            let guest =
                tokio::spawn(async move { drive(&near, Way::Screen(room), inbox, |_| {}).await });
            let wanted = if later {
                "display is off"
            } else {
                "only a Mac"
            };
            assert!(reason(guest).await?.contains(wanted));
            assert!(reason(host.task).await?.contains(wanted));
        }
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
        assert!(host.answer.unwrap().send(Leave::Control).is_err());
        assert!(owner.claim().is_some());
        Ok(())
    }

    #[tokio::test]
    async fn refusals_reach_the_other_side_and_only_one_may_control() -> Result<()> {
        let owner = Owner::default();
        let (first, second) = (pair().await?, pair().await?);
        let mut host = serve(&first.far, &owner);
        host.answer.take().unwrap().send(Leave::Nothing).unwrap();
        assert!(reason(control(&first.near).task)
            .await?
            .contains("declined"));
        reason(host.task).await?;

        let mut host = serve(&first.far, &owner);
        host.answer.take().unwrap().send(Leave::Control).unwrap();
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
            host.answer.take().unwrap().send(Leave::Control).unwrap();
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

    #[cfg(any(target_os = "macos", windows))]
    #[tokio::test]
    async fn copying_works_from_the_other_kind_of_computer() -> Result<()> {
        let (other, pressed, arrived) = match System::here() {
            Some(System::Mac) => (System::Windows, 0xE0, 0xE3),
            _ => (System::Mac, 0xE3, 0xE0),
        };
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        host.answer.take().unwrap().send(Leave::Control).unwrap();
        let (mut tx, mut rx) = pair.near.open_bi().await?;
        let request = Request {
            sound: false,
            pointer: false,
            changes: false,
            version: VERSION,
            back: 0,
            screen: false,
            system: other.number(),
        };
        write(&mut tx, &request).await?;
        let mut sender = Sender::new(read::<Answer>(&mut rx).await?.lease);
        for event in [key(pressed, true), key(6, true)] {
            write(&mut tx, &sender.action(event).unwrap()).await?;
        }
        host.seen.until("key 6 Down").await;
        // Whatever was pressed instead is let go of when control ends.
        tx.finish()?;
        let _ = timeout(Duration::from_secs(5), host.task).await??;
        let mut log = host.seen.log();
        assert_eq!(
            log[..2],
            [format!("key {arrived} Down"), "key 6 Down".into()]
        );
        log[2..].sort();
        let mut released = [format!("key {arrived} Up"), "key 6 Up".into()];
        released.sort();
        assert_eq!(log[2..], released);
        Ok(())
    }

    #[tokio::test]
    async fn a_silent_computer_loses_control() -> Result<()> {
        let pair = pair().await?;
        let mut host = serve(&pair.far, &Owner::default());
        host.answer.take().unwrap().send(Leave::Control).unwrap();
        // Connected and well behaved, except that it never sends a beat.
        let (mut tx, mut rx) = pair.near.open_bi().await?;
        let request = Request {
            sound: false,
            pointer: false,
            changes: false,
            version: VERSION,
            back: 0,
            screen: false,
            system: 0,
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
