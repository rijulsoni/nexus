use crate::{
    files::Incoming,
    input::{self, Control, Job},
    FromPhone, ToPhone, NOISE, PROLOGUE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::{SinkExt, StreamExt};
use snow::TransportState;
use std::{
    io::{Error, ErrorKind},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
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
    /// Dropping this ends the connection.
    _end: oneshot::Sender<()>,
}

#[derive(Default)]
struct Shared {
    active: Option<Active>,
    received: Option<PathBuf>,
    next: u64,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|error| error.into_inner())
}

/// Phone control while it is switched on. Dropping it stops everything.
pub struct Remote {
    link: String,
    shared: Arc<Mutex<Shared>>,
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
    /// The last file a phone sent.
    pub fn received(&self) -> Option<PathBuf> {
        lock(&self.shared).received.clone()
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
    locked: fn() -> bool,
    folder: Arc<Path>,
}

/// Start accepting one phone at a time. `address` goes into the link for the phone to dial,
/// and files from the phone go into `folder`.
pub async fn start(
    name: &str,
    address: IpAddr,
    port: u16,
    control: impl Control,
    locked: fn() -> bool,
    folder: &Path,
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
    let context = Context {
        name: name.to_owned(),
        secret,
        jobs: input::run(control),
        shared: shared.clone(),
        locked,
        folder: folder.into(),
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
    Ok(Remote { link, shared, task })
}

async fn receive(socket: &mut Socket) -> Result<Vec<u8>> {
    match socket.next().await {
        Some(Ok(Message::Binary(bytes))) => Ok(bytes.to_vec()),
        Some(Err(error)) => Err(error.into()),
        _ => Err(Error::new(ErrorKind::ConnectionAborted, "phone left").into()),
    }
}

async fn send(socket: &mut Socket, noise: &mut TransportState, message: &ToPhone) -> Result<()> {
    let plain = serde_json::to_vec(message)?;
    let mut sealed = vec![0; plain.len() + 16];
    let size = noise.write_message(&plain, &mut sealed)?;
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

async fn serve(stream: TcpStream, context: Context) {
    let Ok(Ok((mut socket, mut noise, name))) = timeout(HANDSHAKE, greet(stream, &context)).await
    else {
        return;
    };
    if (context.locked)() {
        let s = "The computer is locked.".into();
        let _ = send(&mut socket, &mut noise, &ToPhone::Error { s }).await;
        let _ = timeout(HANDSHAKE, socket.close(None)).await;
        return;
    }
    let (end, ended) = oneshot::channel();
    let id = {
        let mut shared = lock(&context.shared);
        shared.next += 1;
        // Replacing the previous phone drops its sender, which disconnects it.
        shared.active = Some(Active {
            id: shared.next,
            name,
            _end: end,
        });
        shared.next
    };
    let _guard = Leave {
        id,
        context: context.clone(),
    };
    tokio::select! {
        _ = ended => {}
        _ = converse(&mut socket, &mut noise, &context) => {}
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
        self.step(move || Incoming::create(&folder, &name, size))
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
                Some(ToPhone::Saved { name })
            }
            Self::Failed(s) => Some(ToPhone::FileError { s }),
        }
    }
}

/// Runs even when the connection task is aborted.
struct Leave {
    id: u64,
    context: Context,
}
impl Drop for Leave {
    fn drop(&mut self) {
        let mut shared = lock(&self.context.shared);
        if shared.active.as_ref().is_some_and(|a| a.id == self.id) {
            shared.active = None;
        }
        // When this fails the queue is full or closed, and the input thread also lets go
        // of everything once the feature stops.
        let _ = self.context.jobs.try_send(Job::Release);
    }
}

async fn converse(
    socket: &mut Socket,
    noise: &mut TransportState,
    context: &Context,
) -> Result<()> {
    let name = context.name.clone();
    send(socket, noise, &ToPhone::Hello { name }).await?;
    let mut check = interval(Duration::from_millis(500));
    let mut last = tokio::time::Instant::now();
    let mut inbox = Inbox::default();
    loop {
        let sealed = tokio::select! {
            sealed = receive(socket) => sealed?,
            _ = check.tick() => {
                if (context.locked)() {
                    let s = "The computer is locked.".into();
                    send(socket, noise, &ToPhone::Error { s }).await?;
                    return Ok(());
                }
                if last.elapsed() > SILENCE {
                    return Err(Error::new(ErrorKind::TimedOut, "phone went silent").into());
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
            FromPhone::Ping => Some(ToPhone::Pong),
            FromPhone::GetClip => {
                let (done, result) = oneshot::channel();
                let job = Job::Clipboard(done);
                context.jobs.send(job).await.map_err(|_| gone())?;
                Some(match result.await? {
                    Ok(s) => ToPhone::Clip { s },
                    Err(s) => ToPhone::Error { s },
                })
            }
            input => {
                let (done, result) = oneshot::channel();
                let job = Job::Apply(input, done);
                context.jobs.send(job).await.map_err(|_| gone())?;
                result.await?.err().map(|s| ToPhone::Error { s })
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
    use std::sync::atomic::{AtomicBool, Ordering};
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
    }
    async fn host(locked: fn() -> bool) -> Result<(Remote, Log)> {
        host_in(locked, &std::env::temp_dir()).await
    }
    async fn host_in(locked: fn() -> bool, folder: &Path) -> Result<(Remote, Log)> {
        let log = Log::default();
        let local = [127, 0, 0, 1].into();
        let remote = start("Mac", local, 0, Recorder(log.clone()), locked, folder).await?;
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
            let next = timeout(Duration::from_secs(5), self.socket.next()).await?;
            let Some(Ok(Message::Binary(sealed))) = next else {
                return Err(Error::other("closed").into());
            };
            let mut plain = vec![0; sealed.len()];
            let size = self.noise.read_message(&sealed, &mut plain)?;
            Ok(String::from_utf8(plain[..size].to_vec())?)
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
        assert_eq!(phone.hear().await?, r#"{"t":"hello","name":"Mac"}"#);
        assert_eq!(remote.phone().as_deref(), Some("Pixel"));
        phone.say(r#"{"t":"hold","on":true}"#).await?;
        phone.say(r#"{"t":"move","x":1.5,"y":-2}"#).await?;
        phone.say(r#"{"t":"getclip"}"#).await?;
        assert_eq!(phone.hear().await?, r#"{"t":"clip","s":"copied"}"#);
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
}
