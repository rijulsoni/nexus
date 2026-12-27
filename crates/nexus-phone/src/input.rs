//! Applies phone input on one dedicated thread, so events stay in order and slow system
//! calls never block the network.
use crate::{FromPhone, MediaKey, MouseButton, NamedKey, Way, MAX_TEXT};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::{fmt, time::Instant};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub enum ControlError {
    /// The user has not allowed this app to control the computer. `limited` means macOS
    /// lets it control chosen apps only, which silently drops pointer and key events.
    Permission {
        limited: bool,
    },
    Other(String),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Permission { .. } => f.write_str("this app may not control the computer yet"),
            Self::Other(reason) => f.write_str(reason),
        }
    }
}

/// What a phone may do. Tests replace the real computer with a recorder.
pub trait Control: Send + 'static {
    fn apply(&mut self, input: &FromPhone) -> Result<(), String>;
    /// Let go of anything still held. Runs whenever a phone disconnects.
    fn release(&mut self);
    fn clipboard(&mut self) -> Result<String, String>;
    /// The names of the installed apps.
    fn apps(&mut self) -> Vec<String>;
}

/// Goes to a place on the display with that number, from 0 to 1, while the left button is held or
/// not. Returns where that is.
pub type PointOn = fn(u8, f64, f64, bool) -> Result<(f64, f64), String>;

struct System {
    enigo: Enigo,
    point_on: PointOn,
    holding: bool,
    /// Fractions left over from rounding, so slow movement is not lost.
    rest: [f64; 4],
    /// Where the last movement sent the pointer.
    sent: Option<(i32, i32, Instant)>,
}

/// How long the system may still report where the pointer was before our last movement.
#[cfg(target_os = "macos")]
const SETTLE: std::time::Duration = std::time::Duration::from_millis(60);

/// The area covering every display: left, top, right, bottom.
#[cfg(target_os = "macos")]
fn screen_area() -> Option<(i32, i32, i32, i32)> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> Rect;
    }
    let mut displays = [0u32; 16];
    let mut count = 0;
    // SAFETY: the list holds 16 entries and `count` is a valid place to write.
    if unsafe { CGGetActiveDisplayList(16, displays.as_mut_ptr(), &mut count) } != 0 {
        return None;
    }
    displays[..count.min(16) as usize]
        .iter()
        // SAFETY: takes any display number and returns a plain value.
        .map(|display| unsafe { CGDisplayBounds(*display) })
        .map(|r| {
            let (right, bottom) = (r.x + r.width - 1., r.y + r.height - 1.);
            (r.x as i32, r.y as i32, right as i32, bottom as i32)
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// Since macOS 27.3 an app can count as trusted and still have its events dropped, so the
/// check enigo makes is not enough.
#[cfg(target_os = "macos")]
fn may_post_events(prompt: bool) -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightPostEventAccess() -> bool;
        fn CGRequestPostEventAccess() -> bool;
    }
    // SAFETY: neither function takes arguments or has preconditions.
    unsafe { CGPreflightPostEventAccess() || (prompt && CGRequestPostEventAccess()) }
}
#[cfg(not(target_os = "macos"))]
fn may_post_events(_prompt: bool) -> bool {
    true
}

/// Control of the real computer. With `prompt`, macOS shows its permission dialog. `point_on` is
/// for displays other than the main one.
pub fn system_control(prompt: bool, point_on: PointOn) -> Result<impl Control, ControlError> {
    let settings = Settings {
        open_prompt_to_get_permissions: prompt,
        ..Settings::default()
    };
    let enigo = Enigo::new(&settings).map_err(|error| match error {
        enigo::NewConError::NoPermission => ControlError::Permission { limited: false },
        other => ControlError::Other(other.to_string()),
    })?;
    if !may_post_events(prompt) {
        return Err(ControlError::Permission { limited: true });
    }
    Ok(System {
        enigo,
        point_on,
        holding: false,
        rest: [0.; 4],
        sent: None,
    })
}

impl System {
    fn whole(&mut self, slot: usize, value: f64) -> i32 {
        let total = self.rest[slot] + value;
        self.rest[slot] = total.fract();
        total.trunc() as i32
    }
    #[cfg(target_os = "macos")]
    fn slide(&mut self, x: i32, y: i32) -> enigo::InputResult<()> {
        // macOS moves the pointer a moment after we ask. When messages arrive in a burst,
        // starting from its reported place would throw away the movement still under way.
        let real = self.enigo.location()?;
        let from = match self.sent {
            Some((x, y, time)) if time.elapsed() < SETTLE => (x, y),
            _ => real,
        };
        let (mut x, mut y) = (from.0 + x, from.1 + y);
        if let Some((left, top, right, bottom)) = screen_area() {
            x = x.clamp(left, right);
            y = y.clamp(top, bottom);
        }
        self.sent = Some((x, y, Instant::now()));
        self.enigo
            .move_mouse(x - real.0, y - real.1, Coordinate::Rel)
    }
    #[cfg(not(target_os = "macos"))]
    fn slide(&mut self, x: i32, y: i32) -> enigo::InputResult<()> {
        self.enigo.move_mouse(x, y, Coordinate::Rel)
    }

    /// Press `key` while holding `with`, letting go of both even when something fails.
    fn shortcut(&mut self, with: &[Key], key: Key) -> enigo::InputResult<()> {
        let mut result = Ok(());
        for key in with {
            result = result.and(self.enigo.key(*key, Direction::Press));
        }
        if result.is_ok() {
            result = self.enigo.key(key, Direction::Click);
        }
        for key in with.iter().rev() {
            result = result.and(self.enigo.key(*key, Direction::Release));
        }
        result
    }

    /// The desktop shortcuts for the same trackpad gestures.
    fn swipe(&mut self, way: Way) -> enigo::InputResult<()> {
        #[cfg(target_os = "macos")]
        let (with, key): (&[Key], Key) = match way {
            // The next desktop slides in as the fingers move left.
            Way::Left => (&[Key::Control], Key::RightArrow),
            Way::Right => (&[Key::Control], Key::LeftArrow),
            Way::Up => (&[Key::Control], Key::UpArrow),
            Way::Down => (&[Key::Control], Key::DownArrow),
        };
        #[cfg(not(target_os = "macos"))]
        let (with, key): (&[Key], Key) = match way {
            Way::Left => (&[Key::Control, Key::Meta], Key::RightArrow),
            Way::Right => (&[Key::Control, Key::Meta], Key::LeftArrow),
            Way::Up => (&[Key::Meta], Key::Tab),
            Way::Down => (&[Key::Meta], Key::Unicode('d')),
        };
        self.shortcut(with, key)
    }

    fn zoom(&mut self, closer: bool) -> enigo::InputResult<()> {
        // Looking a character up on macOS is only safe on the main thread, so use the
        // numbers of the = and - keys.
        #[cfg(target_os = "macos")]
        let (with, key) = (Key::Meta, Key::Other(if closer { 24 } else { 27 }));
        #[cfg(not(target_os = "macos"))]
        let (with, key) = (Key::Control, Key::Unicode(if closer { '=' } else { '-' }));
        self.shortcut(&[with], key)
    }

    fn lock(&mut self) -> Result<(), String> {
        // The menu shortcut, with the number of the Q key for the same reason as above.
        #[cfg(target_os = "macos")]
        let done = self
            .shortcut(&[Key::Control, Key::Meta], Key::Other(12))
            .map_err(|error| error.to_string());
        #[cfg(not(target_os = "macos"))]
        let done = {
            #[cfg(target_os = "windows")]
            let (program, arguments) = ("rundll32", ["user32.dll,LockWorkStation"]);
            #[cfg(not(target_os = "windows"))]
            let (program, arguments) = ("loginctl", ["lock-session"]);
            match std::process::Command::new(program).args(arguments).status() {
                Ok(status) if status.success() => Ok(()),
                _ => Err("Couldn’t lock the computer.".to_owned()),
            }
        };
        done
    }

    fn hold(&mut self, on: bool) -> enigo::InputResult<()> {
        if self.holding != on {
            let direction = if on {
                Direction::Press
            } else {
                Direction::Release
            };
            self.enigo.button(Button::Left, direction)?;
            self.holding = on;
        }
        Ok(())
    }
}

impl Control for System {
    fn apply(&mut self, input: &FromPhone) -> Result<(), String> {
        let result = match input {
            FromPhone::Move { x, y } => {
                let (x, y) = (self.whole(0, *x), self.whole(1, *y));
                if (x, y) == (0, 0) {
                    return Ok(());
                }
                self.slide(x, y)
            }
            FromPhone::Point { x, y, d } if *d > 0 => {
                let (x, y) = (self.point_on)(*d, *x, *y, self.holding)?;
                self.sent = Some((x as i32, y as i32, Instant::now()));
                Ok(())
            }
            FromPhone::Point { x, y, .. } => {
                self.enigo.main_display().and_then(|(width, height)| {
                    let at = |share: f64, size: i32| {
                        ((share * f64::from(size)) as i32).clamp(0, (size - 1).max(0))
                    };
                    let (x, y) = (at(*x, width), at(*y, height));
                    self.sent = Some((x, y, Instant::now()));
                    self.enigo.move_mouse(x, y, Coordinate::Abs)
                })
            }
            FromPhone::Scroll { x, y } => {
                let (x, y) = (self.whole(2, *x), self.whole(3, *y));
                let mut result = Ok(());
                for (length, axis) in [(x, Axis::Horizontal), (y, Axis::Vertical)] {
                    if length == 0 {
                        continue;
                    }
                    #[cfg(target_os = "macos")]
                    let step = self.enigo.smooth_scroll(length, axis);
                    // Other systems scroll in lines.
                    #[cfg(not(target_os = "macos"))]
                    let step = self.enigo.scroll(length.signum(), axis);
                    result = result.and(step);
                }
                result
            }
            FromPhone::Click { b } => {
                let button = match b {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                };
                self.hold(false)
                    .and_then(|()| self.enigo.button(button, Direction::Click))
            }
            FromPhone::Hold { on } => self.hold(*on),
            FromPhone::Swipe { d } => self.swipe(*d),
            FromPhone::Zoom { r#in } => self.zoom(*r#in),
            FromPhone::Text { s } => self.enigo.text(s),
            FromPhone::Key { k } => {
                let key = match k {
                    NamedKey::Enter => Key::Return,
                    NamedKey::Backspace => Key::Backspace,
                    NamedKey::Tab => Key::Tab,
                    NamedKey::Escape => Key::Escape,
                    NamedKey::Up => Key::UpArrow,
                    NamedKey::Down => Key::DownArrow,
                    NamedKey::Left => Key::LeftArrow,
                    NamedKey::Right => Key::RightArrow,
                };
                self.enigo.key(key, Direction::Click)
            }
            FromPhone::Media { k } => {
                let key = match k {
                    MediaKey::Play => Key::MediaPlayPause,
                    MediaKey::Next => Key::MediaNextTrack,
                    MediaKey::Previous => Key::MediaPrevTrack,
                    MediaKey::Louder => Key::VolumeUp,
                    MediaKey::Quieter => Key::VolumeDown,
                    MediaKey::Mute => Key::VolumeMute,
                };
                self.enigo.key(key, Direction::Click)
            }
            FromPhone::SetClip { s } => {
                return arboard::Clipboard::new()
                    .and_then(|mut clipboard| clipboard.set_text(s.as_str()))
                    .map_err(|error| error.to_string());
            }
            FromPhone::Launch { name } => return crate::apps::launch(name),
            FromPhone::Lock => return self.lock(),
            FromPhone::Hello { .. }
            | FromPhone::Ping
            | FromPhone::GetClip
            | FromPhone::Apps
            | FromPhone::Screen { .. }
            | FromPhone::Room { .. }
            | FromPhone::Hear { .. }
            | FromPhone::Power { .. }
            | FromPhone::Seen
            | FromPhone::ScreenOff
            | FromPhone::Look { .. }
            | FromPhone::Take { .. }
            | FromPhone::Untake
            | FromPhone::Find { .. }
            | FromPhone::File { .. }
            | FromPhone::FileStop
            | FromPhone::Got { .. }
            | FromPhone::Saved { .. }
            | FromPhone::FileError { .. } => Ok(()),
        };
        result.map_err(|error| error.to_string())
    }

    fn release(&mut self) {
        let _ = self.hold(false);
        self.rest = [0.; 4];
    }

    fn clipboard(&mut self) -> Result<String, String> {
        let text = arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.get_text())
            .map_err(|_| "The computer’s clipboard has no text.".to_owned())?;
        if text.len() > MAX_TEXT {
            return Err("The computer’s clipboard text is too long.".into());
        }
        Ok(text)
    }

    fn apps(&mut self) -> Vec<String> {
        crate::apps::names()
    }
}

pub(crate) enum Job {
    Apply(FromPhone, oneshot::Sender<Result<(), String>>),
    Clipboard(oneshot::Sender<Result<String, String>>),
    Apps(oneshot::Sender<Vec<String>>),
    Release,
}

/// Ends when every sender is gone.
pub(crate) fn run(mut control: impl Control) -> mpsc::Sender<Job> {
    let (send, mut jobs) = mpsc::channel(64);
    std::thread::spawn(move || {
        while let Some(job) = jobs.blocking_recv() {
            match job {
                Job::Apply(input, done) => {
                    let _ = done.send(control.apply(&input));
                }
                Job::Clipboard(done) => {
                    let _ = done.send(control.clipboard());
                }
                Job::Apps(done) => {
                    let _ = done.send(control.apps());
                }
                Job::Release => control.release(),
            }
        }
        control.release();
    });
    send
}
