//! Reads the keyboard and mouse of this Mac for use on another computer. While it runs,
//! this Mac does not react to them, so everything here is built to let go: on the escape
//! shortcut, on any trouble, and when the program ends, because macOS removes the tap then.
use crate::{
    keys::{modifier, usage_of},
    mac_input::OURS,
    screen_locked,
};
use nexus_control::{Button, Event};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
};

type Ref = *mut c_void;
type Callback = extern "C" fn(proxy: Ref, kind: u32, event: Ref, state: Ref) -> Ref;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: Callback,
        state: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, once: bool) -> i32;
    fn CFRelease(value: *const c_void);
    static kCFRunLoopDefaultMode: *const c_void;
}
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> bool;
}

const BUTTON_NUMBER: u32 = 3;
const DELTA_X: u32 = 4;
const DELTA_Y: u32 = 5;
const CODE: u32 = 9;
const USER_DATA: u32 = 42;
const PIXELS_Y: u32 = 96;
const PIXELS_X: u32 = 97;
/// Mouse buttons, movement and drags, keys, modifiers and scrolling.
const KINDS: [u32; 14] = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 22, 25, 26, 27];
/// How often the thread looks up when there is no input.
const LOOK: f64 = 0.05;

const ESCAPE: u32 = 0x29;
const CAPS_LOCK: u32 = 0x39;
/// Control, Option and Command.
const SHORTCUT: u64 = 0x4_0000 | 0x8_0000 | 0x10_0000;

/// Why capture ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Control, Option, Command and Escape.
    Shortcut,
    /// The receiver of the events is gone or cannot keep up.
    Receiver,
    /// macOS switched the tap off, so key releases may have been missed.
    Interrupted,
    Locked,
    /// A password field on this Mac hides the keyboard from programs, so typing would go
    /// there and not to the other computer.
    PasswordField,
}
impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shortcut => "control returned to this Mac",
            Self::Receiver => "the other computer could not keep up",
            Self::Interrupted => "macOS interrupted sharing",
            Self::Locked => "this Mac was locked",
            Self::PasswordField => "a password field on this Mac is active",
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// This Mac handles the event as usual.
    Pass,
    /// Only the other computer gets it.
    Take,
    Stop(Ended),
}

/// Turns macOS events into shared ones. Knows nothing of taps or threads.
struct Reader {
    /// Keys and buttons that went down while capturing.
    keys: BTreeSet<u32>,
    buttons: BTreeSet<Button>,
    /// Returns false when the event could not be handed on.
    give: Box<dyn FnMut(Event) -> bool + Send>,
}

impl Reader {
    fn give(&mut self, event: Event) -> Verdict {
        if (self.give)(event) {
            Verdict::Take
        } else {
            Verdict::Stop(Ended::Receiver)
        }
    }

    fn read(&mut self, kind: u32, event: Ref) -> Verdict {
        // SAFETY: the caller passes a valid event. Reading a missing field gives zero.
        let field = |field| unsafe { CGEventGetIntegerValueField(event, field) };
        // SAFETY: as above.
        let flags = unsafe { CGEventGetFlags(event) };
        // Input that NEXUS itself makes here must not travel back.
        if field(USER_DATA) == OURS {
            return Verdict::Pass;
        }
        match kind {
            5 | 6 | 7 | 27 => self.give(Event::Move {
                x: field(DELTA_X) as f64,
                y: field(DELTA_Y) as f64,
            }),
            22 => self.give(Event::Wheel {
                x: field(PIXELS_X) as f64,
                y: field(PIXELS_Y) as f64,
            }),
            1 => self.button(Button::Left, true),
            2 => self.button(Button::Left, false),
            3 => self.button(Button::Right, true),
            4 => self.button(Button::Right, false),
            // Further buttons have no counterpart, and must not act here either.
            25 | 26 if field(BUTTON_NUMBER) != 2 => Verdict::Take,
            25 => self.button(Button::Middle, true),
            26 => self.button(Button::Middle, false),
            10..=12 => {
                let Some(usage) = usage_of(field(CODE) as u16) else {
                    return Verdict::Take;
                };
                match kind {
                    10 if usage == ESCAPE && flags & SHORTCUT == SHORTCUT => {
                        Verdict::Stop(Ended::Shortcut)
                    }
                    10 => self.key(usage, true),
                    11 => self.key(usage, false),
                    _ => self.modifier(usage, flags),
                }
            }
            _ => Verdict::Pass,
        }
    }

    fn button(&mut self, button: Button, down: bool) -> Verdict {
        if down {
            self.buttons.insert(button);
        } else if !self.buttons.remove(&button) {
            return Verdict::Pass;
        }
        self.give(Event::Button { button, down })
    }

    fn key(&mut self, usage: u32, down: bool) -> Verdict {
        if down {
            self.keys.insert(usage);
        } else if !self.keys.remove(&usage) {
            // Pressed before capture began, so this Mac is still waiting for the release.
            return Verdict::Pass;
        }
        self.give(Event::Key { usage, down })
    }

    fn modifier(&mut self, usage: u32, flags: u64) -> Verdict {
        if usage == CAPS_LOCK {
            // macOS reports only that it switched, not the press and release.
            return match self.key(usage, true) {
                Verdict::Take => self.key(usage, false),
                other => other,
            };
        }
        let Some(mask) = modifier(usage) else {
            return Verdict::Take;
        };
        // The low bits tell the left key from the right one.
        self.key(usage, flags & mask & 0xFFFF != 0)
    }
}

struct State {
    reader: Reader,
    stop: Arc<AtomicBool>,
    ended: Option<Ended>,
}

extern "C" fn tapped(_: Ref, kind: u32, event: Ref, state: Ref) -> Ref {
    // SAFETY: `state` is the box that `capture` keeps alive for as long as the tap exists.
    // Callbacks run only on that thread, inside its run loop, where nothing else uses it.
    let state = unsafe { &mut *state.cast::<State>() };
    if state.ended.is_some() || state.stop.load(Ordering::SeqCst) {
        return event;
    }
    // Two special kinds say that the tap was switched off.
    let verdict = if KINDS.contains(&kind) {
        state.reader.read(kind, event)
    } else {
        Verdict::Stop(Ended::Interrupted)
    };
    match verdict {
        Verdict::Pass => event,
        Verdict::Take => std::ptr::null_mut(),
        Verdict::Stop(why) => {
            state.ended = Some(why);
            // The Escape of the shortcut should do nothing here.
            if why == Ended::Shortcut {
                std::ptr::null_mut()
            } else {
                event
            }
        }
    }
}

/// Gives the keyboard and mouse back to this Mac when dropped, even during a panic.
struct Tap {
    port: Ref,
    source: Ref,
}
impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: both were created in `capture`, are not null and are released once.
        unsafe {
            CGEventTapEnable(self.port, false);
            CGAssociateMouseAndMouseCursorPosition(1);
            CFMachPortInvalidate(self.port);
            CFRelease(self.source);
            CFRelease(self.port);
        }
    }
}

/// Captures until dropped. Dropping waits until this Mac has its keyboard and mouse back.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// `give` gets every event and returns false when it cannot take more. It must not wait:
    /// macOS holds up all input meanwhile. `ended` runs when capture stops by itself.
    pub fn start(
        give: impl FnMut(Event) -> bool + Send + 'static,
        ended: impl FnOnce(Ended) + Send + 'static,
    ) -> Result<Self, String> {
        if screen_locked() {
            return Err(Ended::Locked.to_string());
        }
        // SAFETY: takes no arguments.
        if unsafe { IsSecureEventInputEnabled() } {
            return Err(Ended::PasswordField.to_string());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let state = State {
            reader: Reader {
                keys: BTreeSet::new(),
                buttons: BTreeSet::new(),
                give: Box::new(give),
            },
            stop: stop.clone(),
            ended: None,
        };
        let thread = std::thread::spawn(move || {
            if let Some(why) = capture(state, &ready) {
                ended(why);
            }
        });
        let capture = Self {
            stop,
            thread: Some(thread),
        };
        // Without an answer the thread is gone, and dropping `capture` joins it.
        match started.recv() {
            Ok(true) => Ok(capture),
            _ => Err("macOS does not allow NEXUS to use the keyboard and mouse yet".into()),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            // `ended` may be what drops this, on the capture thread itself.
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

fn capture(state: State, ready: &mpsc::Sender<bool>) -> Option<Ended> {
    let stop = state.stop.clone();
    let state = Box::into_raw(Box::new(state));
    let mask = KINDS.iter().fold(0, |all, kind| all | 1 << kind);
    // SAFETY: `state` outlives the tap, which is dropped before it below. Results are checked
    // before use. The tap sits first at the hardware level and may hold events back.
    let tap = unsafe {
        let port = CGEventTapCreate(0, 0, 0, mask, tapped, state.cast());
        if port.is_null() {
            None
        } else {
            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
            if source.is_null() {
                CFRelease(port);
                None
            } else {
                CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
                // Movement is still reported, but the pointer here stays where it is.
                CGAssociateMouseAndMouseCursorPosition(0);
                CGEventTapEnable(port, true);
                Some(Tap { port, source })
            }
        }
    };
    let _ = ready.send(tap.is_some());
    if tap.is_some() {
        while !stop.load(Ordering::SeqCst) {
            // SAFETY: runs callbacks on this thread. `state` is only touched between runs.
            let ended = unsafe {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, LOOK, true);
                &mut (*state).ended
            };
            // SAFETY: takes no arguments.
            if ended.is_none() && unsafe { IsSecureEventInputEnabled() } {
                *ended = Some(Ended::PasswordField);
            }
            if ended.is_none() && screen_locked() {
                *ended = Some(Ended::Locked);
            }
            if ended.is_some() {
                break;
            }
        }
    }
    drop(tap);
    // SAFETY: made by `Box::into_raw` above, and nothing refers to it once the tap is gone.
    unsafe { Box::from_raw(state) }.ended
}

#[cfg(test)]
mod tests {
    //! These feed real macOS events to the reader. No tap is ever installed.
    use super::*;
    use crate::mac_input::{MacInjector, Made};
    use nexus_control::Press;
    use std::sync::Mutex;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventGetType(event: Ref) -> u32;
        fn CGEventSetFlags(event: Ref, flags: u64);
    }

    type Seen = Arc<Mutex<Vec<Event>>>;
    fn reader() -> (Reader, Seen) {
        let seen = Seen::default();
        let log = seen.clone();
        let give = Box::new(move |event| {
            log.lock().unwrap().push(event);
            true
        });
        let (keys, buttons) = (BTreeSet::new(), BTreeSet::new());
        let reader = Reader {
            keys,
            buttons,
            give,
        };
        (reader, seen)
    }
    fn read(reader: &mut Reader, event: &Made) -> Verdict {
        let kind = unsafe { CGEventGetType(event.0) };
        reader.read(kind, event.0)
    }
    fn take(seen: &Seen) -> Vec<Event> {
        std::mem::take(&mut seen.lock().unwrap())
    }

    #[test]
    fn what_one_mac_reads_another_can_carry_out() {
        let (mut reader, seen) = reader();
        let mut mac = MacInjector::for_tests();
        // Every key there is, down, repeated and up, comes back as the same key.
        for usage in 0x04..=0xE7 {
            // Doubles report the first or the more common of their two names.
            let same = match usage {
                0x32 => 0x31,
                0x46..=0x48 => usage + 0x22,
                other => other,
            };
            for press in [Press::Down, Press::Repeat, Press::Up] {
                let Some(event) = mac.make_key(usage, press).unwrap() else {
                    continue;
                };
                let down = press != Press::Up;
                if usage == CAPS_LOCK {
                    continue;
                }
                assert_eq!(read(&mut reader, &event), Verdict::Take, "{usage:#x}");
                assert_eq!(take(&seen), [Event::Key { usage: same, down }]);
            }
        }
        for button in [Button::Left, Button::Right, Button::Middle] {
            for down in [true, false] {
                let event = mac.make_button(button, down).unwrap();
                assert_eq!(read(&mut reader, &event), Verdict::Take);
                assert_eq!(take(&seen), [Event::Button { button, down }]);
                let event = mac.make_motion(7., -3.).unwrap();
                assert_eq!(read(&mut reader, &event), Verdict::Take);
                assert_eq!(take(&seen), [Event::Move { x: 7., y: -3. }]);
            }
        }
        let event = mac.make_wheel(-4., 9.).unwrap().unwrap();
        assert_eq!(read(&mut reader, &event), Verdict::Take);
        assert_eq!(take(&seen), [Event::Wheel { x: -4., y: 9. }]);
    }

    #[test]
    fn caps_lock_becomes_a_press_and_a_release() {
        let (mut reader, seen) = reader();
        assert_eq!(reader.modifier(CAPS_LOCK, 0x1_0000), Verdict::Take);
        let usage = CAPS_LOCK;
        let key = |down| Event::Key { usage, down };
        assert_eq!(take(&seen), [key(true), key(false)]);
    }

    #[test]
    fn the_shortcut_always_gets_out() {
        let (mut reader, seen) = reader();
        let mut mac = MacInjector::for_tests();
        let escape = mac.make_key(ESCAPE, Press::Down).unwrap().unwrap();
        assert_eq!(read(&mut reader, &escape), Verdict::Take);
        // Shift or Caps Lock on top changes nothing.
        for more in [0, 0x2_0000, 0x1_0000] {
            unsafe { CGEventSetFlags(escape.0, SHORTCUT | more) };
            take(&seen);
            assert_eq!(read(&mut reader, &escape), Verdict::Stop(Ended::Shortcut));
            assert!(take(&seen).is_empty());
        }
    }

    #[test]
    fn keys_held_from_before_are_released_here() {
        let (mut reader, seen) = reader();
        let mut mac = MacInjector::for_tests();
        for usage in [0x04, 0xE3] {
            mac.make_key(usage, Press::Down).unwrap();
            let up = mac.make_key(usage, Press::Up).unwrap().unwrap();
            assert_eq!(read(&mut reader, &up), Verdict::Pass);
        }
        let up = mac.make_button(Button::Left, false).unwrap();
        assert_eq!(read(&mut reader, &up), Verdict::Pass);
        assert!(take(&seen).is_empty());
    }

    #[test]
    fn our_own_input_never_travels_back() {
        let (mut reader, seen) = reader();
        let mut mac = MacInjector::for_tests();
        let events = [
            mac.make_key(0x04, Press::Down).unwrap().unwrap(),
            mac.make_button(Button::Left, true).unwrap(),
            mac.make_motion(1., 1.).unwrap(),
            mac.make_wheel(1., 1.).unwrap().unwrap(),
        ];
        for event in &events {
            event.mark();
            assert_eq!(read(&mut reader, event), Verdict::Pass);
        }
        assert!(take(&seen).is_empty());
    }

    #[test]
    fn a_full_receiver_ends_capture_and_an_ended_one_lets_everything_pass() {
        let mut mac = MacInjector::for_tests();
        let key = mac.make_key(0x04, Press::Down).unwrap().unwrap();
        let (mut reader, _) = reader();
        reader.give = Box::new(|_| false);
        let mut state = State {
            reader,
            stop: Arc::default(),
            ended: None,
        };
        let at = (&raw mut state).cast();
        let null = std::ptr::null_mut();
        assert_eq!(tapped(null, 10, key.0, at), key.0);
        assert_eq!(state.ended, Some(Ended::Receiver));
        state.reader.give = Box::new(|_| panic!("nothing may follow"));
        let at = (&raw mut state).cast();
        assert_eq!(tapped(null, 10, key.0, at), key.0);
        // The tap being switched off ends it too. There is no event to look at then.
        state.ended = None;
        let at = (&raw mut state).cast();
        tapped(null, 0xFFFF_FFFE, null, at);
        assert_eq!(state.ended, Some(Ended::Interrupted));
    }
}
