//! Using this computer's keyboard and mouse on another one, and letting another one use this.
//! One of the two at a time, and never without a yes from the person at the controlled one, given
//! each time or once for a computer that may come without being asked.
#[cfg(any(target_os = "macos", windows))]
use crate::show;
use crate::{split_permission, text, App, Reply};
use nexus_control::{Button, Event, Frame};
use nexus_transport::{
    control::{Connection, Leave, Quality, Room, Taken, Turn, View as Look},
    trust,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{ipc::Response, AppHandle, State, WebviewWindow};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Default)]
pub struct Control {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    last: u64,
    asked: Option<Asked>,
    hosted: Option<Hosted>,
    outgoing: Option<Outgoing>,
    /// How the last use of another computer ended.
    note: Option<Note>,
    /// Someone here stopped that computer, so it is asked about again for a while.
    stopped: Option<(String, Instant)>,
}

/// How long someone who pressed Stop is asked before that computer comes back.
const RESPITE: Duration = Duration::from_secs(5 * 60);

/// How long one who only watches cannot ask again after a no.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const AGAIN: Duration = Duration::from_secs(10);

/// Another computer waits for an answer. Its number keeps a late yes from reaching the next one.
struct Asked {
    id: u64,
    peer: String,
    screen: bool,
    answer: oneshot::Sender<Leave>,
}
struct Hosted {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    id: u64,
    peer: String,
    screen: bool,
    /// It sees the screen, and what it does there is left out.
    only: Arc<AtomicBool>,
    /// It watches and would like to do more.
    wants: bool,
    /// When someone here last said no to that.
    refused: Option<Instant>,
    /// Tells it what it may do from now on.
    leave: watch::Sender<Leave>,
    presence: Arc<Presence>,
    /// Hides the screen from whoever is here, and ends with control.
    #[cfg(any(target_os = "macos", windows))]
    hidden: Option<nexus_platform::Privacy>,
    stop: oneshot::Sender<()>,
}

/// Whether the pointer of the computer in control is on this screen, and how often it came.
#[derive(Default)]
pub struct Presence {
    here: AtomicBool,
    arrivals: AtomicU64,
    /// When something was last done with it.
    used: Mutex<Option<Instant>>,
}
impl Presence {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn touch(&self) {
        *self.used.lock().unwrap() = Some(Instant::now());
    }
    /// For how long nothing was done. A pointer that is not here waits for nothing.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn idle(&self) -> Duration {
        let used = *self.used.lock().unwrap();
        let used = used.filter(|_| self.here.load(Ordering::SeqCst));
        used.map_or(Duration::ZERO, |used| used.elapsed())
    }
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn arrive(&self) {
        self.touch();
        self.appear();
    }
    /// It is here to watch. Nothing is ever done, which is no reason to end it.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn appear(&self) {
        self.arrivals.fetch_add(1, Ordering::SeqCst);
        self.here.store(true, Ordering::SeqCst);
    }
}

/// Where the other computer stands, seen from this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Left,
    Right,
    Above,
    Below,
}

/// What to show over everything else.
#[derive(Clone, Debug, PartialEq)]
pub enum Over {
    /// Another computer uses this one, and its pointer is here.
    Hosted {
        peer: String,
        screen: bool,
        /// It only watches.
        only: bool,
        arrivals: u64,
    },
    /// The pointer of this computer is on another one, which lies on that side.
    Away { peer: String, place: Place },
}

struct Outgoing {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    id: u64,
    peer: String,
    /// The other computer agreed.
    granted: bool,
    /// The keyboard and mouse are there now, and not here.
    driving: bool,
    /// Where the other computer lies. None when it is used through its screen.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    place: Option<Place>,
    /// Its screen is shown here, and this takes what is done in that picture.
    input: Option<mpsc::Sender<Event>>,
    /// How many displays it has, and whether it can add one.
    displays: (u32, bool),
    /// It lets this computer only watch.
    watching: bool,
    /// Someone here asked it for more, and waits for an answer.
    wishing: bool,
    /// Text can be typed there, and this stops what is being typed.
    letters: bool,
    typing: Option<oneshot::Sender<()>>,
    pictures: Option<Arc<tokio::sync::Mutex<Pictures>>>,
    /// How many pixels the page has for them.
    view: Option<watch::Sender<Look>>,
    /// Another display of it, in a window of its own.
    second: Option<Second>,
    stop: oneshot::Sender<()>,
}
struct Second {
    pictures: Arc<tokio::sync::Mutex<Pictures>>,
    view: watch::Sender<Look>,
    /// Ends it when dropped.
    _stop: oneshot::Sender<()>,
}
/// What Tauri calls the window for the second display.
pub const SECOND: &str = "second";
#[derive(Clone, Serialize)]
struct Note {
    peer: String,
    text: String,
    /// Set if asking again may help.
    passing: Option<Passing>,
}
/// Why control ended, if nobody wanted that.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Passing {
    /// The connection broke, or was gone for a moment.
    Lost,
    /// The other computer may still be letting go of what was before.
    Busy,
}
impl Passing {
    fn of(text: &str, closed: bool) -> Option<Self> {
        use nexus_transport::control::{BUSY, WENT_SILENT};
        match text {
            BUSY => Some(Self::Busy),
            WENT_SILENT => Some(Self::Lost),
            _ => closed.then_some(Self::Lost),
        }
    }
}

#[derive(Serialize)]
struct Question {
    id: u64,
    peer: String,
    /// It also wants to see the screen.
    screen: bool,
}
#[derive(Serialize)]
struct Target {
    peer: String,
    granted: bool,
    driving: bool,
    screen: bool,
    displays: u32,
    extra: bool,
    /// This computer sees it, but cannot use it.
    watching: bool,
    /// Someone here asked for more than that.
    wishing: bool,
    /// There is a second window.
    second: bool,
    /// Copied text can be typed there, and that is going on.
    letters: bool,
    typing: bool,
}
#[derive(Serialize)]
pub struct View {
    /// Whether this system can control and be controlled yet.
    supported: bool,
    asked: Option<Question>,
    /// The computer that controls this one.
    hosted: Option<String>,
    /// That computer sees the screen too.
    watched: bool,
    /// And that is all it does.
    only: bool,
    /// It asks to do more.
    wants: bool,
    outgoing: Option<Target>,
    note: Option<Note>,
}

impl Control {
    fn view(&self) -> View {
        View {
            supported: cfg!(any(target_os = "macos", windows)),
            asked: self.asked.as_ref().map(|asked| Question {
                id: asked.id,
                peer: asked.peer.clone(),
                screen: asked.screen,
            }),
            hosted: self.hosted.as_ref().map(|hosted| hosted.peer.clone()),
            watched: self.hosted.as_ref().is_some_and(|hosted| hosted.screen),
            only: self.only_watched(),
            wants: self.hosted.as_ref().is_some_and(|hosted| hosted.wants),
            outgoing: self.outgoing.as_ref().map(|outgoing| Target {
                peer: outgoing.peer.clone(),
                granted: outgoing.granted,
                driving: outgoing.driving,
                screen: outgoing.input.is_some(),
                displays: outgoing.displays.0,
                extra: outgoing.displays.1,
                watching: outgoing.watching,
                wishing: outgoing.wishing,
                second: outgoing.second.is_some(),
                letters: outgoing.letters,
                typing: outgoing.typing.is_some(),
            }),
            note: self.note.clone(),
        }
    }
    /// Text begins to be typed on the computer whose screen is shown. `stop` ends that.
    pub fn typing(&mut self, stop: oneshot::Sender<()>) -> Reply<&mpsc::Sender<Event>> {
        let now = self.outgoing.as_mut().ok_or("no screen is shown now")?;
        if now.watching {
            return Err("that computer lets you only watch".into());
        }
        if !now.letters {
            return Err("that computer has an older version of NEXUS".into());
        }
        if now.typing.is_some() {
            return Err("it is still typing".into());
        }
        let input = now.input.as_ref().ok_or("no screen is shown now")?;
        now.typing = Some(stop);
        Ok(input)
    }
    /// It is done, unless the session is another one by now.
    pub fn typed(&mut self, stopped: &mut oneshot::Receiver<()>) {
        stopped.close();
        if let Some(now) = &mut self.outgoing {
            now.typing.take_if(|stop| stop.is_closed());
        }
    }
    pub fn stop_typing(&mut self) {
        let typing = self.outgoing.as_mut().and_then(|now| now.typing.take());
        if let Some(stop) = typing {
            let _ = stop.send(());
        }
    }
    /// Who controls this computer, and which one this computer may control right now, with
    /// whether the pointer is there.
    pub fn in_use(&self) -> (Option<String>, Option<(String, bool)>) {
        let outgoing = self.outgoing.as_ref().filter(|outgoing| outgoing.granted);
        (
            self.hosted.as_ref().map(|hosted| hosted.peer.clone()),
            outgoing.map(|outgoing| (outgoing.peer.clone(), outgoing.driving)),
        )
    }
    /// The computer that is here sees the screen, and cannot use this computer.
    pub fn only_watched(&self) -> bool {
        self.hosted
            .as_ref()
            .is_some_and(|hosted| hosted.only.load(Ordering::SeqCst))
    }
    pub fn over(&self) -> Option<Over> {
        if let Some(hosted) = &self.hosted {
            let presence = &hosted.presence;
            return presence.here.load(Ordering::SeqCst).then(|| Over::Hosted {
                peer: hosted.peer.clone(),
                screen: hosted.screen,
                only: hosted.only.load(Ordering::SeqCst),
                arrivals: presence.arrivals.load(Ordering::SeqCst),
            });
        }
        let outgoing = self.outgoing.as_ref().filter(|now| now.driving)?;
        Some(Over::Away {
            peer: outgoing.peer.clone(),
            place: outgoing.place?,
        })
    }
    /// Whether someone here stopped that computer a short while ago.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn was_stopped(&self, peer: &str) -> bool {
        let stopped = self.stopped.as_ref();
        stopped.is_some_and(|(who, when)| who == peer && when.elapsed() < RESPITE)
    }
    fn asking(&self, id: u64) -> Option<&Asked> {
        self.asked.as_ref().filter(|asked| asked.id == id)
    }
    /// False when that question is gone.
    fn answer(&mut self, id: u64, leave: Leave) -> bool {
        match self.asked.take_if(|asked| asked.id == id) {
            Some(asked) => asked.answer.send(leave).is_ok(),
            None => false,
        }
    }
}

#[derive(Serialize)]
pub struct Permission {
    limited: bool,
    split: bool,
    /// Only seeing the screen is missing.
    screen: bool,
}

/// What macOS still has to allow, if anything. With `prompt` it shows its own dialog. Windows
/// asks for nothing.
fn missing(prompt: bool) -> Reply<Option<Permission>> {
    match nexus_phone::system_control(prompt, nexus_platform::point_on).map(drop) {
        Ok(()) => Ok(None),
        Err(nexus_phone::ControlError::Permission { limited }) => Ok(Some(Permission {
            limited,
            split: split_permission(),
            screen: false,
        })),
        Err(error) => Err(text(error)),
    }
}

/// The same for showing the screen of this computer.
fn missing_screen(prompt: bool) -> Option<Permission> {
    #[cfg(target_os = "macos")]
    let seen = nexus_platform::may_see_screen(prompt);
    #[cfg(not(target_os = "macos"))]
    let seen = {
        let _ = prompt;
        true
    };
    (!seen).then_some(Permission {
        limited: false,
        split: false,
        screen: true,
    })
}

#[tauri::command]
pub fn control_status(app: State<'_, App>) -> View {
    app.control.lock().unwrap().view()
}

/// Ask a connected computer for control. The pointer goes over the edge where that computer stands.
/// Returns the missing permission instead of asking when this one could not follow through.
#[tauri::command]
pub async fn control_start(
    handle: AppHandle,
    app: State<'_, App>,
    fingerprint: String,
    place: Place,
    prompt: bool,
) -> Reply<Option<Permission>> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Err("Sharing the keyboard and mouse works only on macOS and Windows.".into());
    }
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    if let Some(permission) = missing(prompt)? {
        return Ok(Some(permission));
    }
    start(handle, fingerprint, place, connection)?;
    Ok(None)
}

/// Ask a connected computer to show its screen here and to be used through it. Each picture is
/// sent as one byte, 1 if it needs none before it, followed by the video.
#[tauri::command]
pub async fn screen_start(
    handle: AppHandle,
    app: State<'_, App>,
    fingerprint: String,
    room: Room,
    quality: u8,
    quiet: bool,
) -> Reply<()> {
    let connection = app
        .connection(&fingerprint)
        .ok_or("Connect the computers first.")?;
    look(handle, fingerprint, view(room, quality, quiet), connection)
}

/// Opens a window for another display of the computer whose screen is shown. Async, because
/// Windows cannot make one while it waits for a command.
#[tauri::command]
pub async fn screen_open(handle: AppHandle, name: String) -> Reply<()> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    if let Some(window) = handle.get_webview_window(SECOND) {
        return window.set_focus().map_err(text);
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    let page = WebviewUrl::App("index.html".into());
    WebviewWindowBuilder::new(&handle, SECOND, page)
        .title(format!("{name}, second window"))
        .inner_size(1060., 700.)
        .min_inner_size(480., 320.)
        .build()
        .map(drop)
        .map_err(text)
}

/// The page of that window is ready for the pictures. `screen_next` and `screen_room` from there
/// are about its display.
#[tauri::command]
pub async fn screen_more(app: State<'_, App>, room: Room, quality: u8) -> Reply<()> {
    let mut state = app.control.lock().unwrap();
    let now = state.outgoing.as_mut();
    let now = now.filter(|now| now.granted && now.pictures.is_some());
    let now = now.ok_or("The screen of the other computer is not shown any more.")?;
    let connection = app
        .connection(&now.peer)
        .ok_or("The computers are not connected.")?;
    let (give, pictures) = way();
    let (window, view) = watch::channel(view(room, quality, true));
    let (stop, stopped) = oneshot::channel::<()>();
    now.second = Some(Second {
        pictures: Arc::new(tokio::sync::Mutex::new(pictures)),
        view: window,
        _stop: stop,
    });
    tauri::async_runtime::spawn(async move {
        let show = move |turn| give.turn(turn);
        tokio::select! {
            // Without it, the page finds that there are no more pictures.
            _ = nexus_transport::control::look_too(&connection, view, show) => {}
            _ = stopped => {}
        }
    });
    Ok(())
}

/// The second window was closed.
pub fn second_closed(handle: &AppHandle) {
    use tauri::Manager;
    let app = handle.state::<App>();
    if let Some(now) = &mut app.control.lock().unwrap().outgoing {
        now.second = None;
    };
}

/// What the user does in the picture of the other screen.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Input {
    Point { display: u8, x: f64, y: f64 },
    Key { usage: u32, down: bool },
    Button { button: Pressed, down: bool },
    Wheel { x: f64, y: f64 },
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pressed {
    Left,
    Right,
    Middle,
}
impl From<Input> for Event {
    fn from(input: Input) -> Self {
        match input {
            Input::Point { display, x, y } => Self::Point { display, x, y },
            Input::Key { usage, down } => Self::Key { usage, down },
            Input::Wheel { x, y } => Self::Wheel { x, y },
            Input::Button { button, down } => Self::Button {
                button: match button {
                    Pressed::Left => Button::Left,
                    Pressed::Right => Button::Right,
                    Pressed::Middle => Button::Middle,
                },
                down,
            },
        }
    }
}

/// Not async, because the order matters.
#[tauri::command]
pub fn screen_input(app: State<'_, App>, inputs: Vec<Input>) {
    let mut state = app.control.lock().unwrap();
    let Some(events) = state.outgoing.as_ref().and_then(|now| now.input.as_ref()) else {
        return;
    };
    let kept_up = inputs
        .into_iter()
        .all(|input| events.try_send(input.into()).is_ok());
    if !kept_up {
        // A lost release would leave a key down over there. The end lets go of everything.
        if let Some(outgoing) = state.outgoing.take() {
            let text = "the other computer could not keep up".into();
            state.note = Some(Note {
                peer: outgoing.peer,
                text,
                passing: None,
            });
            let _ = outgoing.stop.send(());
        }
    }
}

enum Piece {
    Picture(Frame, Taken),
    Sound(Vec<u8>),
    /// There is a new place in `Give::pointer`.
    Pointer,
}

/// How much sound may wait for the page, in bytes: one second. A page that is out of sight may not
/// ask for any, and then the sound is left out. Pictures are limited where they arrive.
const MOST_SOUND: usize = 48_000 * 4;

/// Where the pointer of the other computer is, until the page takes it. Only the last place counts.
type Pointer = Arc<Mutex<Option<Vec<u8>>>>;

/// The way to the page.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Give {
    to: mpsc::UnboundedSender<Piece>,
    sound: Arc<AtomicUsize>,
    pointer: Pointer,
}
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
impl Give {
    // Both fail once the page is gone, and then the viewing ends too.
    fn picture(&self, frame: Frame, taken: Taken) {
        let _ = self.to.send(Piece::Picture(frame, taken));
    }
    fn sound(&self, sound: Vec<u8>) {
        let size = sound.len();
        if self.sound.load(Ordering::SeqCst) + size <= MOST_SOUND {
            self.sound.fetch_add(size, Ordering::SeqCst);
            let _ = self.to.send(Piece::Sound(sound));
        }
    }
    fn pointer(&self, place: Vec<u8>) {
        if self.pointer.lock().unwrap().replace(place).is_none() {
            let _ = self.to.send(Piece::Pointer);
        }
    }
    /// Hands on what the page shows. The rest is not for it.
    fn turn(&self, turn: Turn) {
        match turn {
            Turn::Picture(frame, taken) => self.picture(frame, taken),
            Turn::Sound(sound) => self.sound(sound),
            Turn::Pointer(place) => self.pointer(place),
            _ => {}
        }
    }
}

/// Pictures and sound on their way to the page.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Pictures {
    next: mpsc::UnboundedReceiver<Piece>,
    /// How much sound waits in `next`.
    sound: Arc<AtomicUsize>,
    pointer: Pointer,
    /// Those that the page has now.
    handed: Vec<Taken>,
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn way() -> (Give, Pictures) {
    let (to, next) = mpsc::unbounded_channel();
    let sound = Arc::<AtomicUsize>::default();
    let pointer = Pointer::default();
    let pictures = Pictures {
        next,
        sound: sound.clone(),
        pointer: pointer.clone(),
        handed: Vec::new(),
    };
    let give = Give { to, sound, pointer };
    (give, pictures)
}

/// All pictures that are there, or the next one: for each a byte, 1 if it needs none before it,
/// four for its length, and H.264. Sound comes among them, with 2 for the byte, and the place of the pointer over there, with 3. Asking again says that the page has dealt with the last ones.
/// Nothing at all means that it is over.
#[tauri::command]
pub async fn screen_next(window: WebviewWindow, app: State<'_, App>) -> Reply<Response> {
    let pictures = {
        let state = app.control.lock().unwrap();
        let now = state.outgoing.as_ref();
        now.and_then(|now| match window.label() {
            SECOND => now.second.as_ref().map(|second| second.pictures.clone()),
            _ => now.pictures.clone(),
        })
    };
    let mut message = Vec::new();
    let Some(pictures) = pictures else {
        return Ok(Response::new(message));
    };
    let mut pictures = pictures.lock().await;
    for taken in pictures.handed.drain(..) {
        taken.tell();
    }
    let mut next = pictures.next.recv().await;
    while let Some(piece) = next {
        let (kind, data) = match piece {
            Piece::Sound(sound) => {
                pictures.sound.fetch_sub(sound.len(), Ordering::SeqCst);
                (2, sound)
            }
            Piece::Pointer => (
                3,
                pictures.pointer.lock().unwrap().take().unwrap_or_default(),
            ),
            Piece::Picture(frame, taken) => {
                pictures.handed.push(taken);
                (frame.key.into(), frame.data)
            }
        };
        message.push(kind);
        message.extend((data.len() as u32).to_be_bytes());
        message.extend(data);
        next = pictures.next.try_recv().ok();
    }
    Ok(Response::new(message))
}

fn view(room: Room, quality: u8, quiet: bool) -> Look {
    let quality = Quality::from_number(quality);
    Look {
        room,
        quality,
        quiet,
    }
}

/// The page has a different number of pixels for the picture now, or another quality is wanted, or
/// nobody hears the sound.
#[tauri::command]
pub fn screen_room(
    window: WebviewWindow,
    app: State<'_, App>,
    room: Room,
    quality: u8,
    quiet: bool,
) {
    let state = app.control.lock().unwrap();
    let second = window.label() == SECOND;
    let to = state.outgoing.as_ref().and_then(|now| match &now.second {
        Some(now) if second => Some(&now.view),
        None if second => None,
        _ => now.view.as_ref(),
    });
    if let Some(to) = to {
        let _ = to.send(view(room, quality, quiet));
    }
}

/// Give up asking, or take the keyboard and mouse back.
#[tauri::command]
pub fn control_leave(app: State<'_, App>) {
    if let Some(outgoing) = app.control.lock().unwrap().outgoing.take() {
        let _ = outgoing.stop.send(());
    }
}

/// Answer a computer that asked. With `watch` it may only see the screen. A yes without the permission leaves the question open and
/// returns what is missing.
#[tauri::command]
pub async fn control_answer(
    app: State<'_, App>,
    id: u64,
    allow: bool,
    watch: bool,
    prompt: bool,
) -> Reply<Option<Permission>> {
    let asked = app
        .control
        .lock()
        .unwrap()
        .asking(id)
        .map(|asked| asked.screen);
    if let (true, Some(screen)) = (allow, asked) {
        // Watching takes no more than the screen.
        let missing = if watch { None } else { missing(prompt)? };
        if let Some(permission) = missing {
            return Ok(Some(permission));
        }
        if let Some(permission) = screen.then(|| missing_screen(prompt)).flatten() {
            return Ok(Some(permission));
        }
    }
    let leave = match (allow, watch) {
        (false, _) => Leave::Nothing,
        (true, true) => Leave::Watch,
        (true, false) => Leave::Control,
    };
    if app.control.lock().unwrap().answer(id, leave) || !allow {
        Ok(None)
    } else {
        Err("The other computer is no longer asking.".into())
    }
}

/// End the control another computer has over this one.
#[tauri::command]
pub fn control_stop(app: State<'_, App>) {
    let mut state = app.control.lock().unwrap();
    if let Some(hosted) = state.hosted.take() {
        let _ = hosted.stop.send(());
        state.stopped = Some((hosted.peer, Instant::now()));
    }
}

/// Lets the computer that sees this screen use it too, or from now on only watch. That is also the
/// no to one that asks. A yes without the permission changes nothing and returns what is missing.
#[tauri::command]
pub async fn control_change(
    handle: AppHandle,
    app: State<'_, App>,
    peer: String,
    control: bool,
    prompt: bool,
) -> Reply<Option<Permission>> {
    if control {
        if let Some(permission) = missing(prompt)? {
            return Ok(Some(permission));
        }
    }
    let changed = {
        let mut state = app.control.lock().unwrap();
        let hosted = state.hosted.as_mut();
        // Another one may be here by now.
        let hosted = hosted.filter(|hosted| hosted.peer == peer && hosted.screen);
        let hosted = hosted.ok_or("That computer does not see this screen any more.")?;
        if std::mem::take(&mut hosted.wants) && !control {
            hosted.refused = Some(Instant::now());
        }
        let before = hosted.only.swap(!control, Ordering::SeqCst);
        *hosted.presence.used.lock().unwrap() = control.then(Instant::now);
        #[cfg(any(target_os = "macos", windows))]
        if !control {
            hosted.hidden = None;
        }
        let _ = hosted.leave.send(if control {
            Leave::Control
        } else {
            Leave::Watch
        });
        before == control
    };
    if changed {
        use nexus_core::history::What;
        let what = if control {
            What::Watching
        } else {
            What::Seeing
        };
        // Whoever did it is here and knows.
        crate::history::note_quietly(&handle, &peer, what);
    }
    Ok(None)
}

/// Ask the computer that lets this one only watch for more.
#[tauri::command]
pub fn control_wish(app: State<'_, App>) {
    let mut state = app.control.lock().unwrap();
    if let Some(now) = state.outgoing.as_mut().filter(|now| now.watching) {
        let input = now.input.as_ref();
        now.wishing = input.is_some_and(|input| input.try_send(Event::Ask).is_ok());
    }
}

/// Hides the screen from whoever is here while that computer looks at it, or shows it again.
pub fn hide(handle: &AppHandle, peer: &str, on: bool) -> Reply<()> {
    use tauri::Manager;
    let app = handle.state::<App>();
    let mut state = app.control.lock().unwrap();
    let hosted = state
        .hosted
        .as_mut()
        .filter(|hosted| hosted.peer == peer && hosted.screen)
        .ok_or("look at its screen first")?;
    if hosted.only.load(Ordering::SeqCst) {
        return Err("this computer may only watch".into());
    }
    if !on {
        hosted.hidden = None;
    } else if hosted.hidden.is_none() {
        let handle = handle.clone();
        // This computer is locked by then.
        let left = move || control_stop(handle.state());
        hosted.hidden = Some(nexus_platform::Privacy::start(left)?);
    }
    Ok(())
}

/// The computers that may use this one without being asked about.
#[tauri::command]
pub async fn unattended() -> Reply<Vec<String>> {
    let peers = trust::list().map_err(text)?;
    Ok(peers
        .into_iter()
        .filter(|peer| trust::unattended(peer))
        .collect())
}

/// Let a computer see and use this one without being asked about. Returns the missing permission
/// instead of turning it on, because nobody may be here to give it later.
#[tauri::command]
pub async fn unattended_set(
    handle: AppHandle,
    app: State<'_, App>,
    fingerprint: String,
    on: bool,
    prompt: bool,
) -> Reply<Option<Permission>> {
    if on {
        if let Some(permission) = missing(prompt)?.or_else(|| missing_screen(prompt)) {
            return Ok(Some(permission));
        }
    }
    trust::set_unattended(&fingerprint, on).map_err(text)?;
    // A restart needs it, and later nobody may be here to answer.
    #[cfg(target_os = "macos")]
    if on {
        nexus_platform::power::ask_to_restart();
    }
    app.control
        .lock()
        .unwrap()
        .stopped
        .take_if(|(peer, _)| *peer == fingerprint);
    if on && crate::port_of(&mut *app.session.lock().await).is_none() {
        crate::set_listening(handle, app.clone(), true).await?;
    }
    crate::stay_awake(&app).await;
    Ok(None)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start(_: AppHandle, _: String, _: bool, _: Connection) -> Reply<()> {
    Err("not available".into())
}
#[cfg(not(any(target_os = "macos", windows)))]
fn look(_: AppHandle, _: String, _: Look, _: Connection) -> Reply<()> {
    Err("Using another computer through its screen works only on macOS and Windows.".into())
}
/// Without an adapter nothing answers, so a request is refused after a while.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn welcome(_: &AppHandle, _: String, _: Connection) {}

#[cfg(any(target_os = "macos", windows))]
pub use live::welcome;
#[cfg(any(target_os = "macos", windows))]
use live::{look, start};

#[cfg(any(target_os = "macos", windows))]
mod live {
    use super::*;
    use crate::history;
    use nexus_control::Side;
    use nexus_core::history::What;
    use nexus_platform::{come_back, screen_locked, Capture, EdgeWatch, SystemInjector};
    use nexus_transport::control::{self, Pictures, Way};
    use tauri::{async_runtime::spawn, Manager};
    /// About a second of the fastest mice. More than this waiting means the other side hangs.
    const QUEUE: usize = 1024;
    /// Pieces of sound that may wait, of 10 to 20 milliseconds each.
    const SOUNDS: usize = 10;
    /// How often to look whether anything is done.
    const LOOK: Duration = Duration::from_secs(2);

    pub fn start(
        handle: AppHandle,
        peer: String,
        place: Place,
        connection: Connection,
    ) -> Reply<()> {
        let side = match place {
            Place::Left => Side::Left,
            Place::Right => Side::Right,
            Place::Above => Side::Above,
            Place::Below => Side::Below,
        };
        let (id, stopped) = begin(&handle, &peer, None, Some(place))?;
        spawn({
            let handle = handle.clone();
            async move {
                finish(
                    &handle,
                    id,
                    peer,
                    &connection,
                    stopped,
                    drive(&handle, id, side, &connection),
                )
                .await
            }
        });
        Ok(())
    }

    pub fn look(handle: AppHandle, peer: String, view: Look, connection: Connection) -> Reply<()> {
        let (events, inbox) = mpsc::channel(QUEUE);
        let (id, stopped) = begin(&handle, &peer, Some(events), None)?;
        let (give, pictures) = super::way();
        let (window, view) = watch::channel(view);
        if let Some(now) = handle
            .state::<App>()
            .control
            .lock()
            .unwrap()
            .outgoing
            .as_mut()
        {
            now.view = Some(window);
            now.pictures = Some(Arc::new(tokio::sync::Mutex::new(pictures)));
        }
        spawn(async move {
            let show = |turn| match turn {
                Turn::Granted => mark(&handle, id, true),
                Turn::Letters => {
                    let app = handle.state::<App>();
                    if let Some(now) = &mut app.control.lock().unwrap().outgoing {
                        now.letters = true;
                    };
                }
                Turn::Displays(count, extra) => {
                    let app = handle.state::<App>();
                    if let Some(now) = &mut app.control.lock().unwrap().outgoing {
                        now.displays = (count, extra);
                    };
                }
                Turn::Watching(only) => {
                    let app = handle.state::<App>();
                    if let Some(now) = &mut app.control.lock().unwrap().outgoing {
                        now.watching = only;
                        now.wishing = false;
                    };
                }
                turn => give.turn(turn),
            };
            let work = async {
                match control::drive(&connection, Way::Screen(view), inbox, show).await {
                    Ok(()) => Ok("control ended".into()),
                    Err(error) => Err(text(error)),
                }
            };
            finish(&handle, id, peer, &connection, stopped, work).await;
        });
        Ok(())
    }

    /// Notes that this computer uses another one now, unless something else is going on.
    fn begin(
        handle: &AppHandle,
        peer: &str,
        input: Option<mpsc::Sender<Event>>,
        place: Option<Place>,
    ) -> Reply<(u64, oneshot::Receiver<()>)> {
        let app = handle.state::<App>();
        let (stop, stopped) = oneshot::channel::<()>();
        let mut state = app.control.lock().unwrap();
        if state.outgoing.is_some() {
            return Err("You are already using or asking another computer.".into());
        }
        if state.hosted.is_some() || state.asked.is_some() {
            return Err("Another computer is using this one, or asking to.".into());
        }
        state.last += 1;
        state.note = None;
        state.outgoing = Some(Outgoing {
            id: state.last,
            peer: peer.to_owned(),
            granted: false,
            driving: false,
            place,
            input,
            displays: (0, false),
            watching: false,
            wishing: false,
            letters: false,
            typing: None,
            pictures: None,
            view: None,
            second: None,
            stop,
        });
        Ok((state.last, stopped))
    }

    fn mark(handle: &AppHandle, id: u64, driving: bool) {
        let app = handle.state::<App>();
        let mut state = app.control.lock().unwrap();
        if let Some(outgoing) = state.outgoing.as_mut().filter(|now| now.id == id) {
            outgoing.granted = true;
            outgoing.driving = driving;
        }
    }

    /// Does the work until it ends or is stopped, and notes how it ended.
    async fn finish(
        handle: &AppHandle,
        id: u64,
        peer: String,
        connection: &Connection,
        stopped: oneshot::Receiver<()>,
        work: impl std::future::Future<Output = Reply<String>>,
    ) {
        let result = tokio::select! {
            result = work => Some(result),
            _ = stopped => None,
        };
        if let Some(window) = handle.get_webview_window(SECOND) {
            let _ = window.destroy();
        }
        let app = handle.state::<App>();
        let mut state = app.control.lock().unwrap();
        state.outgoing.take_if(|outgoing| outgoing.id == id);
        if let Some(result) = result {
            let text = result.unwrap_or_else(|reason| reason);
            let passing = Passing::of(&text, connection.close_reason().is_some());
            state.note = Some(Note {
                peer,
                text,
                passing,
            });
        }
    }

    /// What moves the keyboard and mouse from one computer to the other.
    enum News {
        Turn(Turn),
        /// The pointer here went over the edge.
        Reached(f64),
        Ended(String),
    }

    /// Returns why it ended. Dropping it at any point gives the keyboard and mouse back.
    async fn drive(
        handle: &AppHandle,
        id: u64,
        side: Side,
        connection: &Connection,
    ) -> Reply<String> {
        let (events, inbox) = mpsc::channel(QUEUE);
        let (tell, news) = mpsc::unbounded_channel();
        let turned = tell.clone();
        let link = control::drive(connection, Way::Beside(side), inbox, move |turn| {
            let _ = turned.send(News::Turn(turn));
        });
        tokio::pin!(link);
        // Owns every sender of events, so its end is also the end of `link`.
        let desk = follow(handle, id, side, events, tell, news);
        tokio::select! {
            result = &mut link => match result {
                Ok(()) => Ok("control ended".into()),
                Err(error) => Err(text(error)),
            },
            why = desk => {
                // Waits until the other side has let go of everything.
                let _ = link.await;
                Ok(why)
            }
        }
    }

    /// Reads the keyboard and mouse while the pointer is there, and watches the edge while it
    /// is here. Never both.
    async fn follow(
        handle: &AppHandle,
        id: u64,
        side: Side,
        events: mpsc::Sender<Event>,
        tell: mpsc::UnboundedSender<News>,
        mut news: mpsc::UnboundedReceiver<News>,
    ) -> String {
        let capture = || {
            let (events, ended) = (events.clone(), tell.clone());
            Capture::start(
                move |event| events.try_send(event).is_ok(),
                move |why| {
                    let _ = ended.send(News::Ended(why.to_string()));
                },
            )
        };
        let watch = || {
            let tell = tell.clone();
            EdgeWatch::start(side, move |height| {
                let _ = tell.send(News::Reached(height));
            })
        };
        let mut captured = None;
        let mut watching = None;
        while let Some(next) = news.recv().await {
            match next {
                News::Turn(Turn::Granted) => match capture() {
                    Ok(started) => captured = Some(started),
                    Err(error) => return error,
                },
                News::Turn(Turn::Back { height }) => {
                    // Before the pointer is placed, because capture holds it in place.
                    drop(captured.take());
                    come_back(side, height);
                    watching = Some(watch());
                }
                News::Reached(height) => {
                    drop(watching.take());
                    // Fails while a password is typed here, for example. Then the pointer stays.
                    match capture() {
                        Ok(started) => {
                            captured = Some(started);
                            if events.send(Event::Enter { height }).await.is_err() {
                                return "control ended".into();
                            }
                        }
                        Err(_) => watching = Some(watch()),
                    }
                }
                News::Turn(_) => {}
                News::Ended(why) => return why,
            }
            mark(handle, id, captured.is_some());
        }
        "control ended".into()
    }

    /// Let the computer at the other end ask for control for as long as it stays connected.
    pub fn welcome(handle: &AppHandle, peer: String, connection: Connection) {
        let handle = handle.clone();
        spawn(async move {
            while connection.close_reason().is_none() {
                let _ = host(&handle, &peer, &connection).await;
                // Keeps a computer that asks again and again from holding this one up.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    fn screen() -> Reply<Pictures> {
        let (give, frames) = mpsc::channel(1);
        let (play, sound) = mpsc::channel(SOUNDS);
        let share = nexus_platform::ScreenShare::start(
            move |frame| give.blocking_send(frame).is_ok(),
            // What finds no room is left out. Late sound is worse than none.
            move |sound| drop(play.try_send(sound)),
        );
        // Showing ends once both of these are gone.
        let share = Arc::new(share);
        let same = share.clone();
        Ok(Pictures {
            frames,
            resize: Box::new(move |room| share.resize(room)),
            displays: nexus_platform::display_count() as u32,
            extra: nexus_platform::can_add_display(),
            quality: Box::new(move |part| same.quality(part)),
            sound,
            pointer: Box::new(nexus_platform::pointer_on),
        })
    }

    /// Clears what one request left behind, however it ended.
    struct Tidy<'a> {
        handle: &'a AppHandle,
        id: u64,
        peer: &'a str,
        /// The other computer was let in.
        began: AtomicBool,
        /// But only to watch.
        only: Arc<AtomicBool>,
    }
    impl Drop for Tidy<'_> {
        fn drop(&mut self) {
            let app = self.handle.state::<App>();
            {
                let mut state = app.control.lock().unwrap();
                state.asked.take_if(|asked| asked.id == self.id);
                state.hosted.take_if(|hosted| hosted.id == self.id);
            }
            if self.began.load(Ordering::SeqCst) {
                let what = if self.only.load(Ordering::SeqCst) {
                    What::Unwatched
                } else {
                    What::Ended
                };
                history::note(self.handle, self.peer, what);
            }
        }
    }

    /// Carries out input, and notes when the pointer comes and goes.
    struct Noticed {
        inner: SystemInjector,
        presence: Arc<Presence>,
    }
    impl nexus_control::Injector for Noticed {
        fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
            self.presence.touch();
            self.inner.motion(x, y)
        }
        fn key(&mut self, usage: u32, press: nexus_control::Press) -> Result<(), String> {
            self.presence.touch();
            self.inner.key(usage, press)
        }
        fn letter(&mut self, letter: char) -> Result<(), String> {
            self.presence.touch();
            self.inner.letter(letter)
        }
        fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
            self.presence.touch();
            self.inner.button(button, down)
        }
        fn wheel(&mut self, x: f64, y: f64) -> Result<(), String> {
            self.presence.touch();
            self.inner.wheel(x, y)
        }
        fn edge(&mut self, side: Side) -> Option<f64> {
            self.inner.edge(side)
        }
        fn enter(&mut self, side: Side, height: f64) -> Result<(), String> {
            self.presence.arrive();
            self.inner.enter(side, height)
        }
        fn point(&mut self, display: u8, x: f64, y: f64) -> Result<(), String> {
            self.presence.touch();
            self.inner.point(display, x, y)
        }
        fn left(&mut self) {
            self.presence.here.store(false, Ordering::SeqCst);
            self.inner.left()
        }
    }

    /// Completes once nothing was done for as long as the user here chose.
    async fn unused(app: &App, presence: &Presence) -> String {
        loop {
            tokio::time::sleep(LOOK).await;
            let prefs = app.chosen.now();
            if prefs.idle().is_some_and(|after| presence.idle() >= after) {
                return format!("nothing was done there for {} minutes", prefs.idle);
            }
        }
    }

    async fn host(handle: &AppHandle, peer: &str, connection: &Connection) -> Reply<()> {
        let app = handle.state::<App>();
        let id = {
            let mut state = app.control.lock().unwrap();
            state.last += 1;
            state.last
        };
        let tidy = Tidy {
            handle,
            id,
            peer,
            began: AtomicBool::new(false),
            only: Arc::default(),
        };
        let (stop, stopped) = oneshot::channel::<()>();
        // Runs only once the other computer has asked.
        let watched = AtomicBool::new(false);
        let approve = async |wish: control::Wish| {
            watched.store(wish.screen, Ordering::SeqCst);
            // Without a permission somebody has to come here anyway.
            let ready = matches!(missing(false), Ok(None))
                && (!wish.screen || missing_screen(false).is_none());
            if ready && trust::unattended(peer) && !app.control.lock().unwrap().was_stopped(peer) {
                return Leave::Control;
            }
            let (answer, answered) = oneshot::channel();
            let peer = peer.to_owned();
            app.control.lock().unwrap().asked = Some(Asked {
                id,
                peer,
                screen: wish.screen,
                answer,
            });
            show(handle);
            let leave = answered.await.unwrap_or_default();
            tidy.only.store(leave == Leave::Watch, Ordering::SeqCst);
            leave
        };
        let allowed = || {
            trust::get(peer).is_ok()
                && !screen_locked()
                && app.control.lock().unwrap().outgoing.is_none()
        };
        let presence = Arc::new(Presence::default());
        let stopped = async {
            tokio::select! {
                _ = stopped => control::STOPPED.to_owned(),
                why = unused(&app, &presence) => why,
            }
        };
        let (leave, changes) = watch::channel(Leave::Nothing);
        let asks = || {
            {
                let mut state = app.control.lock().unwrap();
                let hosted = state.hosted.as_mut().filter(|hosted| hosted.id == id);
                let Some(hosted) = hosted else { return };
                let again = hosted.refused.is_some_and(|at| at.elapsed() < AGAIN);
                if again {
                    let _ = hosted.leave.send(Leave::Watch);
                    return;
                }
                if std::mem::replace(&mut hosted.wants, true) {
                    return;
                }
            }
            show(handle);
        };
        let injector = || {
            let screen = watched.load(Ordering::SeqCst);
            tidy.began.store(true, Ordering::SeqCst);
            let only = tidy.only.load(Ordering::SeqCst);
            let what = if only {
                What::Seeing
            } else if screen {
                What::Watching
            } else {
                What::Controlling
            };
            history::note(handle, peer, what);
            let peer = peer.to_owned();
            // The pointer is here from the start.
            if only {
                presence.appear();
            } else {
                presence.arrive();
            }
            app.control.lock().unwrap().hosted = Some(Hosted {
                id,
                peer,
                screen,
                only: tidy.only.clone(),
                wants: false,
                refused: None,
                leave,
                presence: presence.clone(),
                hidden: None,
                stop,
            });
            Ok(Noticed {
                inner: SystemInjector::default(),
                presence: presence.clone(),
            })
        };
        control::host(
            connection,
            &app.owner,
            approve,
            allowed,
            control::Meanwhile {
                stop: stopped,
                asks,
                leave: changes,
            },
            injector,
            screen,
        )
        .await
        .map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_was_stopped_here_is_asked_about_for_a_while() {
        let mut state = Control::default();
        assert!(!state.was_stopped("B"));
        state.stopped = Some(("B".into(), Instant::now()));
        assert!(state.was_stopped("B") && !state.was_stopped("C"));
        state.stopped = Instant::now()
            .checked_sub(RESPITE)
            .map(|when| ("B".into(), when));
        assert!(!state.was_stopped("B"));
    }

    #[test]
    fn only_what_nobody_wanted_passes() {
        use nexus_transport::control::{BUSY, WENT_SILENT};
        assert_eq!(Passing::of(BUSY, false), Some(Passing::Busy));
        assert_eq!(Passing::of(WENT_SILENT, false), Some(Passing::Lost));
        assert_eq!(Passing::of("timed out", true), Some(Passing::Lost));
        let stopped = "control was stopped on the other computer";
        assert_eq!(Passing::of(stopped, false), None);
    }

    #[test]
    fn sound_that_nobody_asks_for_does_not_pile_up() {
        let (give, mut pictures) = way();
        for _ in 0..500 {
            give.sound(vec![0; 3840]);
        }
        let mut waiting = 0;
        while let Ok(Piece::Sound(sound)) = pictures.next.try_recv() {
            pictures.sound.fetch_sub(sound.len(), Ordering::SeqCst);
            waiting += sound.len();
        }
        assert_eq!(waiting, MOST_SOUND);
        // There is room again.
        give.sound(vec![0; 3840]);
        assert!(pictures.next.try_recv().is_ok());
    }

    #[test]
    fn a_late_answer_never_reaches_the_next_question() {
        let mut state = Control::default();
        let (answer, mut answered) = oneshot::channel();
        let peer = "B".to_owned();
        state.asked = Some(Asked {
            id: 2,
            peer,
            screen: false,
            answer,
        });
        assert!(!state.answer(1, Leave::Watch));
        assert!(state.asking(2).is_some() && answered.try_recv().is_err());
        assert!(state.answer(2, Leave::Watch));
        assert_eq!(answered.try_recv(), Ok(Leave::Watch));
        assert!(!state.answer(2, Leave::Control));
    }
}
