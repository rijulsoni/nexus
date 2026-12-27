use crate::{
    input::{self, Control, Job},
    outbox::{name_of, Next as Queued, Outgoing, Queue, Sending, Sent},
    shelf::{self, Folder, Looking},
    view::{Next, Showing, View},
    FromPhone, Power, ToPhone, NOISE, PROLOGUE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::{SinkExt, StreamExt};
use nexus_core::files::Incoming;
use snow::TransportState;
use std::{
    io::{Error, ErrorKind},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot, Notify},
    task::JoinSet,
    time::{interval, timeout},
};
use tokio_tungstenite::{
    accept_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
    WebSocketStream,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Socket = WebSocketStream<TcpStream>;

/// The largest Noise message.
const MAX_FRAME: usize = 65_535;
const HANDSHAKE: Duration = Duration::from_secs(5);
/// The phone pings every two seconds.
const SILENCE: Duration = Duration::from_secs(6);
const MAX_PENDING: usize = 8;

struct Active {
    id: u64,
    name: String,
    /// It is looking at the screen.
    watching: bool,
    /// Dropping this ends the connection.
    _end: oneshot::Sender<()>,
}

#[derive(Default)]
struct Shared {
    active: Option<Active>,
    received: Option<PathBuf>,
    queue: Queue,
    next: u64,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|error| error.into_inner())
}

/// Phone control while it is switched on. Dropping it stops everything.
pub struct Remote {
    link: String,
    shared: Arc<Mutex<Shared>>,
    changed: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Remote {
    /// The text for the QR code. Anyone who has it can control this computer.
    pub fn link(&self) -> &str {
        &self.link
    }
    /// The name of the connected phone.
    pub fn phone(&self) -> Option<String> {
        let shared = lock(&self.shared);
        shared.active.as_ref().map(|active| active.name.clone())
    }
    /// Whether the connected phone is looking at the screen.
    pub fn watching(&self) -> bool {
        let shared = lock(&self.shared);
        shared.active.as_ref().is_some_and(|active| active.watching)
    }
    /// The last file a phone sent.
    pub fn received(&self) -> Option<PathBuf> {
        lock(&self.shared).received.clone()
    }
    /// Send files to the connected phone, one after another. False when there is no phone.
    pub fn send_files(&self, paths: Vec<PathBuf>) -> bool {
        let mut shared = lock(&self.shared);
        if shared.active.is_none() {
            return false;
        }
        shared.queue.sent = None;
        shared
            .queue
            .next
            .extend(paths.into_iter().map(Queued::picked));
        self.changed.notify_one();
        true
    }
    /// Give up on the file being sent and those behind it.
    pub fn stop_sending(&self) {
        lock(&self.shared).queue.stop = true;
        self.changed.notify_one();
    }
    pub fn sending(&self) -> Option<Sending> {
        let shared = lock(&self.shared);
        let mut sending = shared.queue.sending.clone()?;
        sending.waiting = shared.queue.next.len();
        Some(sending)
    }
    /// How the last file to the phone ended.
    pub fn sent(&self) -> Option<Sent> {
        lock(&self.shared).queue.sent.clone()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.task.abort();
        lock(&self.shared).active = None;
    }
}

#[derive(Clone)]
struct Context {
    name: String,
    secret: [u8; 32],
    jobs: mpsc::Sender<Job>,
    shared: Arc<Mutex<Shared>>,
    changed: Arc<Notify>,
    folder: Arc<Path>,
    computer: Arc<Computer>,
    /// The phone at the other end, once it said its name.
    phone: String,
    /// Whether it was told that this phone looks at the screen.
    watching: Arc<AtomicBool>,
}
impl Context {
    fn tell(&self, did: Did) {
        (self.computer.tell)(&self.phone, did);
    }
    fn watch(&self, on: bool) {
        if self.watching.swap(on, Ordering::SeqCst) != on {
            self.tell(if on { Did::Look } else { Did::LookAway });
        }
    }
}

/// Something that a phone did here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    /// It can use the pointer and the keyboard from now on.
    Connect,
    Disconnect,
    Look,
    LookAway,
    /// A file from it arrived, under this name.
    Send(String),
    /// It has a file from here.
    Get(String),
    /// The same, but nobody here sent it. Someone asked for it on the phone. Or a folder of this
    /// name, whose files are on their way.
    Take(String),
    /// It looks into the folders here.
    Browse,
    Power(Power),
}

/// What the system does for a phone, apart from input.
pub struct Computer {
    pub locked: fn() -> bool,
    /// Begins to show the screen, or says why not.
    pub show: Box<Show>,
    /// Does this soon after it returned, so that an answer still gets away. May take a while.
    pub power: fn(Power) -> std::result::Result<(), String>,
    /// What is in a folder, or where one can begin. May take a while.
    pub look: Arc<LookInto>,
    /// What has these words in its name, in a folder and all inside, or wherever one can begin.
    /// May take a while, but ends soon once the last one says so.
    pub find: Arc<Find>,
    /// Hears what the phone of this name does. Must not take long.
    pub tell: Box<Tell>,
}
type LookInto = dyn Fn(Option<&Path>) -> std::result::Result<Folder, String> + Send + Sync;
type Find = dyn Fn(Option<&Path>, &str, &dyn Fn() -> bool) -> std::result::Result<Folder, String>
    + Send
    + Sync;
type Tell = dyn Fn(&str, Did) + Send + Sync;
type Show = dyn Fn() -> std::result::Result<View, String> + Send + Sync;

/// Start accepting one phone at a time. `address` goes into the link for the phone to dial,
/// and files from the phone go into `folder`.
pub async fn start(
    name: &str,
    address: IpAddr,
    port: u16,
    control: impl Control,
    folder: &Path,
    computer: Computer,
) -> Result<Remote> {
    let mut listener = TcpListener::bind(("0.0.0.0", port)).await;
    // A listener that was just stopped can hold its port for a moment.
    for _ in 0..20 {
        match &listener {
            Err(error) if error.kind() == ErrorKind::AddrInUse => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                listener = TcpListener::bind(("0.0.0.0", port)).await;
            }
            _ => break,
        }
    }
    let listener = listener?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)?;
    let host = std::net::SocketAddr::new(address, listener.local_addr()?.port());
    let link = format!(
        "nexus://phone?v=1&a={host}&k={}",
        URL_SAFE_NO_PAD.encode(secret)
    );
    let shared = Arc::<Mutex<Shared>>::default();
    let changed = Arc::<Notify>::default();
    let context = Context {
        name: name.to_owned(),
        secret,
        jobs: input::run(control),
        shared: shared.clone(),
        changed: changed.clone(),
        folder: folder.into(),
        computer: Arc::new(computer),
        phone: String::new(),
        watching: Arc::default(),
    };
    let task = tokio::spawn(async move {
        // Aborting this task drops the set, which ends every connection.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                incoming = listener.accept(), if connections.len() < MAX_PENDING => {
                    match incoming {
                        Ok((stream, _)) => {
                            connections.spawn(serve(stream, context.clone()));
                        }
                        Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                    }
                }
                Some(_) = connections.join_next() => {}
            }
        }
    });
    Ok(Remote {
        link,
        shared,
        changed,
        task,
    })
}

async fn receive(socket: &mut Socket) -> Result<Vec<u8>> {
    match socket.next().await {
        Some(Ok(Message::Binary(bytes))) => Ok(bytes.to_vec()),
        Some(Err(error)) => Err(error.into()),
        _ => Err(Error::new(ErrorKind::ConnectionAborted, "phone left").into()),
    }
}

async fn send(socket: &mut Socket, noise: &mut TransportState, message: &ToPhone) -> Result<()> {
    pass(socket, noise, &serde_json::to_vec(message)?).await
}

async fn pass(socket: &mut Socket, noise: &mut TransportState, plain: &[u8]) -> Result<()> {
    let mut sealed = vec![0; plain.len() + 16];
    let size = noise.write_message(plain, &mut sealed)?;
    sealed.truncate(size);
    timeout(HANDSHAKE, socket.send(Message::Binary(sealed.into()))).await??;
    Ok(())
}

fn open(noise: &mut TransportState, sealed: &[u8]) -> Result<Vec<u8>> {
    let mut plain = vec![0; sealed.len()];
    let size = noise.read_message(sealed, &mut plain)?;
    plain.truncate(size);
    Ok(plain)
}

fn parse(plain: &[u8]) -> Result<FromPhone> {
    let message: FromPhone = serde_json::from_slice(plain)?;
    if !message.is_valid() {
        return Err(Error::new(ErrorKind::InvalidData, "invalid phone message").into());
    }
    Ok(message)
}

/// Completes only for a phone that knows the secret. Returns the name it gave.
async fn greet(stream: TcpStream, context: &Context) -> Result<(Socket, TransportState, String)> {
    let _ = stream.set_nodelay(true);
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let mut socket = accept_async_with_config(stream, Some(config)).await?;
    let mut noise = snow::Builder::new(NOISE.parse()?)
        .prologue(PROLOGUE)?
        .psk(0, &context.secret)?
        .build_responder()?;
    let mut scratch = [0u8; 256];
    noise.read_message(&receive(&mut socket).await?, &mut scratch)?;
    let size = noise.write_message(&[], &mut scratch)?;
    let reply = scratch[..size].to_vec();
    socket.send(Message::Binary(reply.into())).await?;
    let mut noise = noise.into_transport_mode()?;
    // The first sealed message proves that this is a live phone and not a replayed greeting.
    let FromPhone::Hello { name } = parse(&open(&mut noise, &receive(&mut socket).await?)?)? else {
        return Err(Error::new(ErrorKind::InvalidData, "expected a greeting").into());
    };
    let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    Ok((
        socket,
        noise,
        if name.is_empty() {
            "Phone".into()
        } else {
            name
        },
    ))
}

async fn serve(stream: TcpStream, mut context: Context) {
    let Ok(Ok((mut socket, mut noise, name))) = timeout(HANDSHAKE, greet(stream, &context)).await
    else {
        return;
    };
    if (context.computer.locked)() {
        let s = "The computer is locked.".into();
        let _ = send(&mut socket, &mut noise, &ToPhone::Error { s }).await;
        let _ = timeout(HANDSHAKE, socket.close(None)).await;
        return;
    }
    context.phone = name.clone();
    context.watching = Arc::default();
    let (end, ended) = oneshot::channel();
    let id = {
        let mut shared = lock(&context.shared);
        shared.next += 1;
        shared.queue.clear("another phone connected");
        // Replacing the previous phone drops its sender, which disconnects it.
        shared.active = Some(Active {
            id: shared.next,
            name,
            watching: false,
            _end: end,
        });
        shared.next
    };
    let _guard = Leave {
        id,
        context: context.clone(),
    };
    context.tell(Did::Connect);
    tokio::select! {
        biased;
        _ = ended => {}
        _ = converse(&mut socket, &mut noise, &context, id) => {}
    }
    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
}

/// The file being received on one connection. Disk work runs on a thread made for waiting.
#[derive(Default)]
struct Inbox(Option<Incoming>);
impl Inbox {
    async fn begin(&mut self, folder: &Arc<Path>, name: String, size: u64) -> Step {
        self.0 = None;
        let folder = folder.clone();
        self.step(move || {
            if size > crate::outbox::MAX_SIZE {
                return Err(std::io::Error::other("the file is larger than 4 GB"));
            }
            Incoming::create(&folder, &name, size)
        })
        .await
    }
    async fn add(&mut self, bytes: Vec<u8>) -> Step {
        // The rest of a file that already failed is still on its way.
        let Some(mut file) = self.0.take() else {
            return Step::Nothing;
        };
        self.step(move || file.write(&bytes[1..]).map(|()| file))
            .await
    }
    async fn step(
        &mut self,
        work: impl FnOnce() -> std::io::Result<Incoming> + Send + 'static,
    ) -> Step {
        let work = move || {
            let file = work()?;
            if file.is_complete() {
                file.finish().map(Err)
            } else {
                Ok(Ok(file))
            }
        };
        match tokio::task::spawn_blocking(work).await {
            Ok(Ok(Ok(file))) => {
                let n = file.received;
                self.0 = Some(file);
                Step::Got(n)
            }
            Ok(Ok(Err(path))) => Step::Saved(path),
            Ok(Err(error)) => Step::Failed(error.to_string()),
            Err(_) => Step::Failed("saving stopped".into()),
        }
    }
}
enum Step {
    Nothing,
    Got(u64),
    Saved(PathBuf),
    Failed(String),
}
impl Step {
    fn reply(self, context: &Context) -> Option<ToPhone> {
        match self {
            Self::Nothing => None,
            Self::Got(n) => Some(ToPhone::Got { n }),
            Self::Saved(path) => {
                let name = path.file_name().unwrap_or_default();
                let name = name.to_string_lossy().into_owned();
                lock(&context.shared).received = Some(path);
                context.tell(Did::Send(name.clone()));
                Some(ToPhone::Saved { name })
            }
            Self::Failed(s) => Some(ToPhone::FileError { s }),
        }
    }
}

/// Sends the queued files on one connection.
#[derive(Default)]
struct Outbox {
    current: Option<Outgoing>,
    last: u32,
}
impl Outbox {
    /// Send as much as the phone has room for.
    async fn pump(
        &mut self,
        socket: &mut Socket,
        noise: &mut TransportState,
        context: &Context,
    ) -> Result<()> {
        let shared = &context.shared;
        loop {
            let stop = std::mem::take(&mut lock(shared).queue.stop);
            if stop {
                lock(shared).queue.clear("stopped");
                if let Some(Outgoing { id, .. }) = self.current.take() {
                    send(socket, noise, &ToPhone::FileStop { id }).await?;
                }
            }
            let Some(current) = &mut self.current else {
                let (next, left) = {
                    let mut shared = lock(shared);
                    let Some(next) = shared.queue.next.pop_front() else {
                        return Ok(());
                    };
                    shared.queue.sending = Some(Sending {
                        name: name_of(&next.path),
                        done: 0,
                        size: 0,
                        waiting: 0,
                    });
                    (next, shared.queue.next.len())
                };
                let Queued {
                    path,
                    within,
                    wanted,
                } = next;
                self.last += 1;
                let (id, name) = (self.last, name_of(&path));
                match tokio::task::spawn_blocking(move || Outgoing::open(&path, id)).await? {
                    Ok(mut file) => {
                        file.part = !within.is_empty();
                        file.wanted = wanted;
                        let size = file.size;
                        if let Some(sending) = &mut lock(shared).queue.sending {
                            sending.size = size;
                        }
                        self.current = Some(file);
                        let file = ToPhone::File {
                            id,
                            name,
                            size,
                            within,
                            left,
                        };
                        send(socket, noise, &file).await?;
                    }
                    Err(error) => {
                        lock(shared).queue.end(Some(error.to_string()));
                        if wanted {
                            let s = format!("Couldn’t get {name}: {error}.");
                            send(socket, noise, &ToPhone::Error { s }).await?;
                        }
                    }
                }
                continue;
            };
            if !current.has_room() {
                return Ok(());
            }
            match current.read().await {
                Ok(piece) => pass(socket, noise, &piece).await?,
                Err(error) => {
                    let id = current.id;
                    self.current = None;
                    lock(shared).queue.end(Some(error.to_string()));
                    send(socket, noise, &ToPhone::FileStop { id }).await?;
                }
            }
        }
    }

    /// What the phone says about a file. Answers about an earlier file are ignored.
    fn heard(&mut self, id: u32, news: News, context: &Context) -> Result<()> {
        let Some(current) = self.current.as_mut().filter(|file| file.id == id) else {
            return Ok(());
        };
        let mut shared = lock(&context.shared);
        let queue = &mut shared.queue;
        let mut arrived = None;
        match news {
            News::Took(n) if current.took(n) => {
                if let Some(sending) = &mut queue.sending {
                    sending.done = n;
                }
                return Ok(());
            }
            News::Saved if current.took(current.size) && current.is_taken() => {
                arrived = queue.sending.as_ref().map(|file| file.name.clone());
                queue.end(None);
            }
            News::Failed(reason) => {
                let reason = reason.chars().filter(|c| !c.is_control()).take(200);
                queue.end(Some(reason.collect()));
            }
            _ => return Err(Error::new(ErrorKind::InvalidData, "impossible progress").into()),
        }
        let (wanted, part) = (current.wanted, current.part);
        self.current = None;
        drop(shared);
        // A whole folder was told when it was asked for.
        if let Some(name) = arrived.filter(|_| !part) {
            context.tell(if wanted {
                Did::Take(name)
            } else {
                Did::Get(name)
            });
        }
        Ok(())
    }
}
enum News {
    Took(u64),
    Saved,
    Failed(String),
}

/// Runs even when the connection task is aborted.
struct Leave {
    id: u64,
    context: Context,
}
impl Drop for Leave {
    fn drop(&mut self) {
        {
            let mut shared = lock(&self.context.shared);
            if shared.active.as_ref().is_some_and(|a| a.id == self.id) {
                shared.active = None;
                shared.queue.clear("the phone disconnected");
            }
        }
        self.context.watch(false);
        self.context.tell(Did::Disconnect);
        // When this fails the queue is full or closed, and the input thread also lets go
        // of everything once the feature stops.
        let _ = self.context.jobs.try_send(Job::Release);
    }
}

/// What the phone gets for this path, and the name if that is a folder.
fn wanted(path: PathBuf) -> std::result::Result<(Option<String>, Vec<Queued>), String> {
    if !path.is_dir() {
        return Ok((None, vec![Queued::wanted(path, String::new())]));
    }
    let name = name_of(&path);
    let files = shelf::files_in(&path).map_err(|why| format!("Couldn’t get {name}: {why}."))?;
    let next = files
        .into_iter()
        .map(|(path, within)| Queued::wanted(path, within));
    Ok((Some(name), next.collect()))
}

async fn converse(
    socket: &mut Socket,
    noise: &mut TransportState,
    context: &Context,
    id: u64,
) -> Result<()> {
    let hello = ToPhone::Hello {
        name: context.name.clone(),
        screen: true,
        power: true,
        files: true,
        find: true,
        hear: true,
    };
    send(socket, noise, &hello).await?;
    let watching = |on| {
        let mut shared = lock(&context.shared);
        if let Some(active) = shared.active.as_mut().filter(|active| active.id == id) {
            active.watching = on;
        }
        drop(shared);
        context.watch(on);
    };
    let mut showing: Option<Showing> = None;
    let mut check = interval(Duration::from_millis(500));
    let mut last = tokio::time::Instant::now();
    let mut inbox = Inbox::default();
    let mut outbox = Outbox::default();
    let mut looking = Looking::default();
    loop {
        outbox.pump(socket, noise, context).await?;
        let sealed = tokio::select! {
            // What the phone says goes before the next piece of a picture.
            biased;
            sealed = receive(socket) => sealed?,
            _ = context.changed.notified() => continue,
            _ = check.tick() => {
                if (context.computer.locked)() {
                    let s = "The computer is locked.".into();
                    send(socket, noise, &ToPhone::Error { s }).await?;
                    return Ok(());
                }
                if last.elapsed() > SILENCE {
                    return Err(Error::new(ErrorKind::TimedOut, "phone went silent").into());
                }
                continue;
            }
            found = looking.next() => {
                send(socket, noise, &found).await?;
                continue;
            }
            next = Showing::next(&mut showing) => {
                match next {
                    Next::Piece(text) => {
                        timeout(HANDSHAKE, socket.send(Message::Text(text.into()))).await??;
                    }
                    Next::Ended(s) => {
                        showing = None;
                        watching(false);
                        send(socket, noise, &ToPhone::ScreenOff { s }).await?;
                    }
                }
                continue;
            }
        };
        last = tokio::time::Instant::now();
        let gone = || Error::other("input thread stopped");
        let plain = open(noise, &sealed)?;
        if plain.first() == Some(&0) {
            if let Some(reply) = inbox.add(plain).await.reply(context) {
                send(socket, noise, &reply).await?;
            }
            continue;
        }
        let reply = match parse(&plain)? {
            FromPhone::Hello { .. } => None,
            FromPhone::File { name, size } => {
                let step = inbox.begin(&context.folder, name, size).await;
                step.reply(context)
            }
            FromPhone::FileStop => {
                inbox = Inbox::default();
                None
            }
            FromPhone::Got { id, n } => {
                outbox.heard(id, News::Took(n), context)?;
                None
            }
            FromPhone::Saved { id } => {
                outbox.heard(id, News::Saved, context)?;
                None
            }
            FromPhone::FileError { id, s } => {
                outbox.heard(id, News::Failed(s), context)?;
                None
            }
            FromPhone::Ping => Some(ToPhone::Pong),
            FromPhone::Screen { w, h, d } => {
                // The one before must be gone first.
                drop(showing.take());
                let begun = (context.computer.show)().and_then(Showing::new);
                watching(begun.is_ok());
                Some(match begun {
                    Ok((begun, k)) => {
                        begun.resize(w, h, d);
                        let n = begun.displays();
                        showing = Some(begun);
                        ToPhone::Screen { k, n }
                    }
                    Err(s) => ToPhone::ScreenOff { s },
                })
            }
            FromPhone::Power { w } => {
                let power = context.computer.power;
                let done = tokio::task::spawn_blocking(move || power(w)).await?;
                if done.is_ok() {
                    context.tell(Did::Power(w));
                }
                done.err().map(|s| ToPhone::Error { s })
            }
            FromPhone::Room { w, h, d } => {
                showing.iter().for_each(|showing| showing.resize(w, h, d));
                None
            }
            FromPhone::Hear { on } => {
                showing.iter_mut().for_each(|showing| showing.hear(on));
                None
            }
            FromPhone::Seen => {
                showing.iter_mut().for_each(Showing::seen);
                None
            }
            FromPhone::ScreenOff => {
                showing = None;
                watching(false);
                None
            }
            FromPhone::Look { p, n, from } => {
                let look = context.computer.look.clone();
                let begun = looking.begin(move || {
                    let found = shelf::place(&p, &n).and_then(|place| look(place.as_deref()));
                    match found {
                        Ok(found) => shelf::page(found, from),
                        Err(s) => ToPhone::NoFolder { s },
                    }
                });
                if begun {
                    context.tell(Did::Browse);
                    None
                } else {
                    let s = "The computer still looks into the last folder.".into();
                    Some(ToPhone::NoFolder { s })
                }
            }
            FromPhone::Find { p, s } => {
                let find = context.computer.find.clone();
                let begun = looking.search(move |stop| {
                    let stopped = || stop.load(Ordering::SeqCst);
                    let found =
                        shelf::place(&p, "").and_then(|place| find(place.as_deref(), &s, &stopped));
                    match found {
                        Ok(found) => shelf::found(found, s),
                        Err(s) => ToPhone::NoFolder { s },
                    }
                });
                if begun {
                    context.tell(Did::Browse);
                    None
                } else {
                    let s = "The computer still looks into the last folder.".into();
                    Some(ToPhone::NoFolder { s })
                }
            }
            FromPhone::Take { p, n } => match shelf::place(&p, &n) {
                // The next round sends it.
                Ok(Some(path)) => {
                    let taken = tokio::task::spawn_blocking(move || wanted(path)).await?;
                    let queued = taken.and_then(|(folder, files)| {
                        let mut shared = lock(&context.shared);
                        let next = &mut shared.queue.next;
                        if next.len() + files.len() > 2 * shelf::MOST {
                            return Err("Wait until some of the files are here.".into());
                        }
                        next.extend(files);
                        Ok(folder)
                    });
                    match queued {
                        Ok(folder) => {
                            folder
                                .into_iter()
                                .for_each(|name| context.tell(Did::Take(name)));
                            None
                        }
                        Err(s) => Some(ToPhone::Error { s }),
                    }
                }
                _ => Some(ToPhone::Error {
                    s: "There is no such file.".into(),
                }),
            },
            FromPhone::Untake => {
                lock(&context.shared).queue.next.retain(|next| !next.wanted);
                None
            }
            FromPhone::GetClip => {
                let (done, result) = oneshot::channel();
                let job = Job::Clipboard(done);
                context.jobs.send(job).await.map_err(|_| gone())?;
                Some(match result.await? {
                    Ok(s) => ToPhone::Clip { s },
                    Err(s) => ToPhone::Error { s },
                })
            }
            FromPhone::Apps => {
                let (done, result) = oneshot::channel();
                let job = Job::Apps(done);
                context.jobs.send(job).await.map_err(|_| gone())?;
                let names = result.await?;
                Some(ToPhone::Apps { names })
            }
            input => {
                let locks = input == FromPhone::Lock;
                let (done, result) = oneshot::channel();
                let job = Job::Apply(input, done);
                context.jobs.send(job).await.map_err(|_| gone())?;
                let done = result.await?;
                if locks && done.is_ok() {
                    context.tell(Did::Power(Power::Lock));
                }
                done.err().map(|s| ToPhone::Error { s })
            }
        };
        if let Some(reply) = reply {
            send(socket, noise, &reply).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::{connect_async, MaybeTlsStream};

    type Log = Arc<Mutex<Vec<String>>>;
    struct Recorder(Log);
    impl Control for Recorder {
        fn apply(&mut self, input: &FromPhone) -> std::result::Result<(), String> {
            self.0.lock().unwrap().push(format!("{input:?}"));
            Ok(())
        }
        fn release(&mut self) {
            self.0.lock().unwrap().push("release".into());
        }
        fn clipboard(&mut self) -> std::result::Result<String, String> {
            Ok("copied".into())
        }
        fn apps(&mut self) -> Vec<String> {
            vec!["Notes".into()]
        }
    }
    fn no_screen() -> std::result::Result<View, String> {
        Err("no screen".into())
    }
    fn computer(
        locked: fn() -> bool,
        show: impl Fn() -> std::result::Result<View, String> + Send + Sync + 'static,
    ) -> Computer {
        Computer {
            locked,
            show: Box::new(show),
            power: |what| match what {
                Power::Restart => Err("it cannot restart".into()),
                _ => Ok(()),
            },
            look: Arc::new(|_| Err("no folders".into())),
            find: Arc::new(|_, _, _| Err("no folders".into())),
            tell: Box::new(|_, _| {}),
        }
    }
    async fn host(locked: fn() -> bool) -> Result<(Remote, Log)> {
        host_in(locked, &std::env::temp_dir()).await
    }
    async fn host_in(locked: fn() -> bool, folder: &Path) -> Result<(Remote, Log)> {
        let log = Log::default();
        let local = [127, 0, 0, 1].into();
        let remote = start(
            "Mac",
            local,
            0,
            Recorder(log.clone()),
            folder,
            computer(locked, no_screen),
        )
        .await?;
        Ok((remote, log))
    }
    fn parts(link: &str) -> (String, [u8; 32]) {
        let query = link.strip_prefix("nexus://phone?v=1&a=").unwrap();
        let (address, key) = query.split_once("&k=").unwrap();
        let key = URL_SAFE_NO_PAD.decode(key).unwrap();
        (format!("ws://{address}"), key.try_into().unwrap())
    }

    struct Phone {
        socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
        noise: TransportState,
    }
    impl Phone {
        async fn dial(url: &str, secret: &[u8; 32]) -> Result<Self> {
            let (mut socket, _) = connect_async(url).await?;
            let mut noise = snow::Builder::new(NOISE.parse()?)
                .prologue(PROLOGUE)?
                .psk(0, secret)?
                .build_initiator()?;
            let mut buffer = [0u8; 256];
            let size = noise.write_message(&[], &mut buffer)?;
            let first = buffer[..size].to_vec();
            socket.send(Message::Binary(first.into())).await?;
            let Some(Ok(Message::Binary(reply))) = socket.next().await else {
                return Err(Error::other("refused").into());
            };
            noise.read_message(&reply, &mut buffer)?;
            let noise = noise.into_transport_mode()?;
            let mut phone = Self { socket, noise };
            phone.say(r#"{"t":"hello","name":"Pixel\u001b"}"#).await?;
            Ok(phone)
        }
        async fn say(&mut self, text: &str) -> Result<()> {
            self.pass(text.as_bytes()).await
        }
        async fn pass(&mut self, plain: &[u8]) -> Result<()> {
            let mut sealed = vec![0; plain.len() + 16];
            self.noise.write_message(plain, &mut sealed)?;
            self.socket.send(Message::Binary(sealed.into())).await?;
            Ok(())
        }
        async fn hear(&mut self) -> Result<String> {
            Ok(String::from_utf8(self.hear_bytes().await?)?)
        }
        async fn hear_bytes(&mut self) -> Result<Vec<u8>> {
            let next = timeout(Duration::from_secs(5), self.socket.next()).await?;
            let Some(Ok(Message::Binary(sealed))) = next else {
                return Err(Error::other("closed").into());
            };
            let mut plain = vec![0; sealed.len()];
            let size = self.noise.read_message(&sealed, &mut plain)?;
            plain.truncate(size);
            Ok(plain)
        }
    }
    async fn eventually(check: impl Fn() -> bool) {
        for _ in 0..500 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition was not reached");
    }

    #[tokio::test]
    async fn delivers_input_in_order_and_lets_go_on_disconnect() -> Result<()> {
        let (remote, log) = host(|| false).await?;
        let (url, secret) = parts(remote.link());
        let mut phone = Phone::dial(&url, &secret).await?;
        assert_eq!(
            phone.hear().await?,
            r#"{"t":"hello","name":"Mac","screen":true,"power":true,"files":true,"find":true,"hear":true}"#
        );
        assert_eq!(remote.phone().as_deref(), Some("Pixel"));
        phone.say(r#"{"t":"hold","on":true}"#).await?;
        phone.say(r#"{"t":"move","x":1.5,"y":-2}"#).await?;
        phone.say(r#"{"t":"getclip"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"clip","s":"copied"}"#);
        phone.say(r#"{"t":"power","w":"sleep"}"#).await?;
        phone.say(r#"{"t":"power","w":"restart"}"#).await?;
        let refused = r#"{"t":"error","s":"it cannot restart"}"#;
        assert_eq!(phone.hear().await?, refused);
        phone.say(r#"{"t":"apps"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"apps","names":["Notes"]}"#);
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        drop(phone);
        eventually(|| remote.phone().is_none()).await;
        eventually(|| log.lock().unwrap().len() == 3).await;
        assert_eq!(
            *log.lock().unwrap(),
            ["Hold { on: true }", "Move { x: 1.5, y: -2.0 }", "release"]
        );
        Ok(())
    }

    #[tokio::test]
    async fn rejects_a_wrong_secret_and_bad_messages() -> Result<()> {
        let (remote, log) = host(|| false).await?;
        let (url, secret) = parts(remote.link());
        assert!(Phone::dial(&url, &[7; 32]).await.is_err());
        assert!(remote.phone().is_none());
        for bad in [
            r#"{"t":"run","s":"ls"}"#,
            r#"{"t":"move","x":1e9,"y":0}"#,
            r#"{"t":"click","b":"left","extra":1}"#,
            r#"{"t":"point","x":1.1,"y":0}"#,
            r#"{"t":"power","w":"explode"}"#,
            "not json",
        ] {
            let mut phone = Phone::dial(&url, &secret).await?;
            phone.hear().await?;
            phone.say(bad).await?;
            assert!(phone.hear().await.is_err(), "{bad}");
        }
        assert!(log.lock().unwrap().iter().all(|entry| entry == "release"));
        Ok(())
    }

    #[tokio::test]
    async fn a_new_phone_replaces_the_old_and_stopping_ends_all() -> Result<()> {
        let (remote, log) = host(|| false).await?;
        let (url, secret) = parts(remote.link());
        let mut first = Phone::dial(&url, &secret).await?;
        first.hear().await?;
        let mut second = Phone::dial(&url, &secret).await?;
        second.hear().await?;
        assert!(first.hear().await.is_err());
        assert!(remote.phone().is_some());
        drop(remote);
        assert!(second.hear().await.is_err());
        assert!(Phone::dial(&url, &secret).await.is_err());
        eventually(|| log.lock().unwrap().iter().any(|entry| entry == "release")).await;
        Ok(())
    }

    #[tokio::test]
    async fn saves_files_without_replacing_any_and_drops_partial_ones() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let names = || {
            let entries = std::fs::read_dir(folder.path()).unwrap();
            let mut names: Vec<_> = entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        let (remote, _log) = host_in(|| false, folder.path()).await?;
        let (url, secret) = parts(remote.link());
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;
        for (body, saved) in [("first", "a.txt"), ("other", "a 2.txt")] {
            phone
                .say(r#"{"t":"file","name":"../a.txt","size":5}"#)
                .await?;
            assert_eq!(phone.hear().await?, r#"{"t":"got","n":0}"#);
            phone.pass(format!("\0{}", &body[..3]).as_bytes()).await?;
            assert_eq!(phone.hear().await?, r#"{"t":"got","n":3}"#);
            phone.pass(format!("\0{}", &body[3..]).as_bytes()).await?;
            let reply = format!(r#"{{"t":"saved","name":"{saved}"}}"#);
            assert_eq!(phone.hear().await?, reply);
            assert_eq!(std::fs::read_to_string(folder.path().join(saved))?, body);
        }
        assert_eq!(remote.received(), Some(folder.path().join("a 2.txt")));
        // An empty file is complete at once.
        phone.say(r#"{"t":"file","name":"empty","size":0}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"saved","name":"empty"}"#);
        // Too much data ends the file, but not the connection.
        phone.say(r#"{"t":"file","name":"b","size":1}"#).await?;
        phone.hear().await?;
        phone.pass(b"\0too long").await?;
        assert!(phone.hear().await?.contains("fileerror"));
        phone.pass(b"\0late").await?;
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        assert_eq!(names(), ["a 2.txt", "a.txt", "empty"]);
        // Leaving halfway leaves nothing behind.
        phone.say(r#"{"t":"file","name":"c","size":9}"#).await?;
        phone.hear().await?;
        assert_eq!(names().len(), 4);
        drop(phone);
        eventually(|| names().len() == 3).await;
        Ok(())
    }

    #[tokio::test]
    async fn tells_what_the_phone_did() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let told = Arc::new(Mutex::new(Vec::new()));
        let (list, gives) = (told.clone(), Arc::new(Mutex::new(Vec::new())));
        let show = move || {
            let (give, pictures) = mpsc::channel(1);
            gives.lock().unwrap().push(give);
            Ok(View {
                pictures,
                sounds: mpsc::channel(1).1,
                displays: 1,
                resize: Box::new(|_, _, _| {}),
                quality: Box::new(|_| {}),
            })
        };
        let tell = move |name: &str, did| list.lock().unwrap().push((name.to_owned(), did));
        let inside = folder.path().to_str().unwrap().to_owned();
        let computer = Computer {
            look: Arc::new(move |place: Option<&Path>| match place {
                None => Ok(Folder {
                    folder: String::new(),
                    parent: String::new(),
                    entries: vec![crate::Entry {
                        name: "Home".into(),
                        path: inside.clone(),
                        folder: true,
                        size: 0,
                    }],
                    more: false,
                }),
                Some(_) => Err("that computer does not let NEXUS see this folder".into()),
            }),
            find: Arc::new(|place, words, _| {
                let place = place.ok_or("write what to look for")?;
                Ok(Folder {
                    folder: place.to_str().unwrap().into(),
                    parent: String::new(),
                    entries: vec![crate::Entry {
                        name: format!("{words}.txt"),
                        path: place.join("in").join("a.txt").to_str().unwrap().into(),
                        folder: false,
                        size: 2,
                    }],
                    more: true,
                })
            }),
            tell: Box::new(tell),
            ..computer(|| false, show)
        };
        let recorder = Recorder(Log::default());
        let local = [127, 0, 0, 1].into();
        let remote = start("Mac", local, 0, recorder, folder.path(), computer).await?;
        let (url, secret) = parts(remote.link());
        // Whoever has no secret is nobody.
        let _ = Phone::dial(&url, &[7; 32]).await;
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;
        phone.say(r#"{"t":"file","name":"a.txt","size":2}"#).await?;
        phone.hear().await?;
        phone.pass(&[0, 1, 2]).await?;
        assert!(phone.hear().await?.contains("saved"));
        remote.send_files(vec![folder.path().join("a.txt")]);
        phone.hear().await?;
        phone.hear_bytes().await?;
        phone.say(r#"{"t":"saved","id":1}"#).await?;
        phone.say(r#"{"t":"look","p":"","n":"","from":0}"#).await?;
        let first: serde_json::Value = serde_json::from_str(&phone.hear().await?)?;
        let home = first["entries"][0]["p"].as_str().unwrap().to_owned();
        assert!(first["entries"][0].get("s").is_none() && first["more"] == false);
        let ask = |t: &str, n: &str| {
            let mut ask = serde_json::json!({ "t": t, "p": home, "n": n });
            if t == "look" {
                ask["from"] = 0.into();
            }
            ask.to_string()
        };
        phone.say(&ask("look", "")).await?;
        assert!(phone.hear().await?.starts_with(r#"{"t":"nofolder""#));
        let find = |p: &str| serde_json::json!({ "t": "find", "p": p, "s": "a" }).to_string();
        phone.say(&find("")).await?;
        assert!(phone.hear().await?.starts_with(r#"{"t":"nofolder""#));
        phone.say(&find(&home)).await?;
        let found: serde_json::Value = serde_json::from_str(&phone.hear().await?)?;
        assert_eq!(
            (&found["t"], &found["words"]),
            (&"found".into(), &"a".into())
        );
        assert!(found["more"] == true && found["entries"][0]["p"].is_string());
        phone.say(&ask("take", "none.txt")).await?;
        assert!(phone.hear().await?.starts_with(r#"{"t":"error""#));
        // A whole folder, whose files say where they belong. The second one is not wanted any more.
        std::fs::create_dir_all(folder.path().join("Trip/One"))?;
        for name in ["b.txt", "One/c.txt"] {
            std::fs::write(folder.path().join("Trip").join(name), [3])?;
        }
        phone.say(&ask("take", "Trip")).await?;
        let file = r#"{"t":"file","id":3,"name":"c.txt","size":1,"within":"Trip/One","left":1}"#;
        assert_eq!(phone.hear().await?, file);
        assert_eq!(phone.hear_bytes().await?, [0, 3]);
        phone.say(r#"{"t":"untake"}"#).await?;
        phone.say(r#"{"t":"saved","id":3}"#).await?;
        phone.say(&ask("take", "a.txt")).await?;
        let file = r#"{"t":"file","id":4,"name":"a.txt","size":2}"#;
        assert_eq!(phone.hear().await?, file);
        assert_eq!(phone.hear_bytes().await?, [0, 1, 2]);
        phone.say(r#"{"t":"saved","id":4}"#).await?;
        // Asking again while it looks is nothing new, and a refusal is nothing done.
        for _ in 0..2 {
            phone.say(r#"{"t":"screen","w":800,"h":600}"#).await?;
            phone.hear().await?;
        }
        phone.say(r#"{"t":"power","w":"restart"}"#).await?;
        phone.hear().await?;
        phone.say(r#"{"t":"power","w":"sleep"}"#).await?;
        phone.say(r#"{"t":"lock"}"#).await?;
        phone.say(r#"{"t":"ping"}"#).await?;
        phone.hear().await?;
        drop(phone);
        eventually(|| told.lock().unwrap().last().unwrap().1 == Did::Disconnect).await;
        let told = told.lock().unwrap();
        assert!(told.iter().all(|(name, _)| name == "Pixel"));
        let did: Vec<_> = told.iter().map(|(_, did)| did.clone()).collect();
        let wanted = [
            Did::Connect,
            Did::Send("a.txt".into()),
            Did::Get("a.txt".into()),
            Did::Browse,
            Did::Browse,
            Did::Browse,
            Did::Browse,
            Did::Take("Trip".into()),
            Did::Take("a.txt".into()),
            Did::Look,
            Did::Power(Power::Sleep),
            Did::Power(Power::Lock),
            Did::LookAway,
            Did::Disconnect,
        ];
        assert_eq!(did, wanted);
        Ok(())
    }

    #[tokio::test]
    async fn sends_files_as_fast_as_the_phone_takes_them() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = |name: &str| folder.path().join(name);
        let body: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        std::fs::write(path("big.bin"), &body)?;
        std::fs::write(path("empty"), "")?;
        let (remote, _log) = host(|| false).await?;
        assert!(!remote.send_files(vec![path("empty")]));
        let (url, secret) = parts(remote.link());
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;

        // Only four pieces come before the phone answers.
        assert!(remote.send_files(vec![path("big.bin"), path("empty")]));
        let file = r#"{"t":"file","id":1,"name":"big.bin","size":200000,"left":1}"#;
        assert_eq!(phone.hear().await?, file);
        let mut got = Vec::new();
        for _ in 0..4 {
            let piece = phone.hear_bytes().await?;
            assert_eq!(piece[0], 0);
            got.extend_from_slice(&piece[1..]);
        }
        assert_eq!(got.len(), 128 * 1024);
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        assert_eq!(remote.sending().unwrap().waiting, 1);
        phone.say(r#"{"t":"got","id":1,"n":131072}"#).await?;
        while got.len() < body.len() {
            got.extend_from_slice(&phone.hear_bytes().await?[1..]);
        }
        assert!(got == body);
        assert_eq!(remote.sending().unwrap().done, 131_072);
        phone.say(r#"{"t":"saved","id":1}"#).await?;
        let empty = r#"{"t":"file","id":2,"name":"empty","size":0}"#;
        assert_eq!(phone.hear().await?, empty);
        phone.say(r#"{"t":"saved","id":2}"#).await?;
        let sent = |name: &str, error: Option<&str>| {
            let (name, error) = (name.into(), error.map(Into::into));
            Some(Sent { name, error })
        };
        eventually(|| remote.sent() == sent("empty", None)).await;
        assert!(remote.sending().is_none());

        // A folder is refused here. The phone can refuse a file, and late answers do nothing.
        remote.send_files(vec![folder.path().into()]);
        eventually(|| {
            remote
                .sent()
                .is_some_and(|s| s.error.unwrap().contains("folders"))
        })
        .await;
        remote.send_files(vec![path("big.bin")]);
        assert!(phone.hear().await?.contains(r#""id":4"#));
        phone
            .say(r#"{"t":"fileerror","id":4,"s":"no\u001b space"}"#)
            .await?;
        eventually(|| remote.sent() == sent("big.bin", Some("no space"))).await;
        phone.say(r#"{"t":"got","id":4,"n":9}"#).await?;
        for _ in 0..4 {
            phone.hear_bytes().await?;
        }

        // Stopping here tells the phone, and leaving ends what was on its way.
        remote.send_files(vec![path("big.bin"), path("empty")]);
        phone.hear().await?;
        for _ in 0..4 {
            phone.hear_bytes().await?;
        }
        remote.stop_sending();
        assert_eq!(phone.hear().await?, r#"{"t":"filestop","id":5}"#);
        assert_eq!(remote.sent(), sent("big.bin", Some("stopped")));
        remote.send_files(vec![path("big.bin")]);
        phone.hear().await?;
        drop(phone);
        eventually(|| remote.phone().is_none()).await;
        assert_eq!(
            remote.sent(),
            sent("big.bin", Some("the phone disconnected"))
        );

        // Claiming more than was sent ends the connection.
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;
        remote.send_files(vec![path("big.bin")]);
        phone.hear().await?;
        phone.say(r#"{"t":"got","id":1,"n":200000}"#).await?;
        eventually(|| remote.phone().is_none()).await;
        Ok(())
    }

    #[tokio::test]
    async fn locking_the_computer_disconnects_and_blocks_phones() -> Result<()> {
        static LOCKED: AtomicBool = AtomicBool::new(false);
        let (remote, _log) = host(|| LOCKED.load(Ordering::SeqCst)).await?;
        let (url, secret) = parts(remote.link());
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;
        LOCKED.store(true, Ordering::SeqCst);
        assert!(phone.hear().await?.contains("locked"));
        assert!(phone.hear().await.is_err());
        let mut again = Phone::dial(&url, &secret).await?;
        assert!(again.hear().await?.contains("locked"));
        eventually(|| remote.phone().is_none()).await;
        Ok(())
    }

    #[tokio::test]
    async fn the_screen_waits_for_the_phone_and_ends_with_it() -> Result<()> {
        use crate::Picture;
        use aes_gcm::{
            aead::{Aead, KeyInit},
            Aes256Gcm, Nonce,
        };
        use base64::engine::general_purpose::STANDARD;
        use tokio_tungstenite::tungstenite::Error as Broken;

        let log = Log::default();
        let (rooms, gives) = (log.clone(), Arc::new(Mutex::new(Vec::new())));
        let plays = Arc::new(Mutex::new(Vec::new()));
        let (given, played) = (gives.clone(), plays.clone());
        let show = move || {
            let (give, pictures) = mpsc::channel(8);
            given.lock().unwrap().push(give);
            let (play, sounds) = mpsc::channel(8);
            played.lock().unwrap().push(play);
            let rooms = rooms.clone();
            Ok(View {
                pictures,
                sounds,
                displays: 2,
                resize: Box::new(move |w, h, d| {
                    rooms.lock().unwrap().push(format!("{w} {h} on {d}"));
                }),
                quality: Box::new(|_| {}),
            })
        };
        let local = [127, 0, 0, 1].into();
        let (recorder, folder) = (Recorder(log.clone()), std::env::temp_dir());
        let remote = start("Mac", local, 0, recorder, &folder, computer(|| false, show)).await?;
        let (url, secret) = parts(remote.link());
        let mut phone = Phone::dial(&url, &secret).await?;
        phone.hear().await?;
        phone.say(r#"{"t":"screen","w":1080,"h":1920}"#).await?;
        let answer: serde_json::Value = serde_json::from_str(&phone.hear().await?)?;
        assert!(answer["t"] == "screen" && answer["n"] == 2 && remote.watching());
        let key: [u8; 32] = STANDARD
            .decode(answer["k"].as_str().unwrap())?
            .try_into()
            .unwrap();
        let cipher = Aes256Gcm::new(&key.into());
        let give = gives.lock().unwrap()[0].clone();
        let data: Vec<u8> = (0..100_000u32).map(|at| (at % 251) as u8).collect();
        for whole in [true, false, false, false] {
            let data = if whole { data.clone() } else { vec![7] };
            give.send(Ok(Picture { whole, data })).await?;
        }
        let mut count = 0u64;
        let mut open = |sealed: &str| {
            let mut nonce = [0; 12];
            nonce[4..].copy_from_slice(&count.to_be_bytes());
            count += 1;
            let sealed = STANDARD.decode(sealed).unwrap();
            cipher
                .decrypt(&Nonce::from(nonce), sealed.as_slice())
                .unwrap()
        };
        let mut all = Vec::<u8>::new();
        for kinds in [vec![1, 1, 1, 3], vec![2], vec![2]] {
            for kind in kinds {
                let Some(Ok::<_, Broken>(Message::Text(text))) = phone.socket.next().await else {
                    panic!("no picture");
                };
                let piece = open(&text);
                assert_eq!(piece[0], kind);
                all.extend(&piece[1..]);
            }
        }
        assert!(all[..data.len()] == data && all[data.len()..] == [7, 7]);
        // The fourth waits until one was taken, while everything else goes on.
        let more = timeout(Duration::from_millis(100), phone.socket.next()).await;
        assert!(more.is_err());
        // Nobody asked for this sound.
        let play = plays.lock().unwrap()[0].clone();
        play.send(vec![1; 4]).await?;
        phone.say(r#"{"t":"point","x":0.5,"y":1}"#).await?;
        phone.say(r#"{"t":"room","w":1920,"h":1080,"d":1}"#).await?;
        phone.say(r#"{"t":"point","x":0.5,"y":1,"d":1}"#).await?;
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        // Sound does not wait for pictures to be taken.
        phone.say(r#"{"t":"hear","on":true}"#).await?;
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        play.send(vec![2; 4]).await?;
        let Some(Ok(Message::Text(text))) = phone.socket.next().await else {
            panic!("no sound");
        };
        assert_eq!(open(&text), [4, 2, 2, 2, 2]);
        phone.say(r#"{"t":"hear","on":false}"#).await?;
        phone.say(r#"{"t":"ping"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"pong"}"#);
        play.send(vec![3; 4]).await?;
        phone.say(r#"{"t":"seen"}"#).await?;
        let Some(Ok(Message::Text(text))) = phone.socket.next().await else {
            panic!("no picture");
        };
        assert_eq!(open(&text), [2, 7]);
        let said = [
            "1080 1920 on 0",
            "Point { x: 0.5, y: 1.0, d: 0 }",
            "1920 1080 on 1",
            "Point { x: 0.5, y: 1.0, d: 1 }",
        ];
        assert_eq!(*log.lock().unwrap(), said);
        // Looking away, leaving and a reason from the computer all end it.
        phone.say(r#"{"t":"screenoff"}"#).await?;
        eventually(|| give.is_closed() && !remote.watching()).await;
        phone.say(r#"{"t":"screen","w":1080,"h":1920}"#).await?;
        phone.hear().await?;
        let give = gives.lock().unwrap()[1].clone();
        give.send(Err("no display is on".into())).await?;
        assert_eq!(
            phone.hear().await?,
            r#"{"t":"screenoff","s":"no display is on"}"#
        );
        assert!(give.is_closed() && !remote.watching());
        phone.say(r#"{"t":"screen","w":1080,"h":1920}"#).await?;
        phone.hear().await?;
        let give = gives.lock().unwrap()[2].clone();
        drop(phone);
        eventually(|| give.is_closed() && !remote.watching()).await;
        // The number that adds a display is not for phones.
        for bad in [
            r#"{"t":"screen","w":1080,"h":1920,"d":255}"#,
            r#"{"t":"room","w":1080,"h":1920,"d":255}"#,
            r#"{"t":"point","x":0,"y":0,"d":255}"#,
        ] {
            let mut phone = Phone::dial(&url, &secret).await?;
            phone.hear().await?;
            phone.say(bad).await?;
            assert!(phone.hear().await.is_err());
        }
        Ok(())
    }
}
