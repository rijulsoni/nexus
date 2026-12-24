//! Reads the keyboard and mouse of this computer for use on another one. While it runs,
//! Windows does not react to them, so everything here is built to let go: on the escape
//! shortcut, on any trouble, and when the program ends, because Windows removes hooks then.
use crate::{
    pc::{Area, PcReader, Stroke},
    reader::{Reader, Verdict},
    screen_locked,
    win_input::{display_at, pointer, OURS},
    Ended, CHECK,
};
use nexus_control::{Button, Event};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_READOBJECTS},
    },
    UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW,
            SetCursorPos, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, HHOOK, HOOKPROC,
            KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG, MSLLHOOKSTRUCT, MWMO_INPUTAVAILABLE,
            PM_REMOVE, QS_ALLINPUT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP,
            WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
            WM_RBUTTONDOWN, WM_RBUTTONUP,
        },
    },
};

/// How often the thread looks up when there is no input, in milliseconds.
pub(crate) const LOOK: u32 = 50;
/// Virtual keys of the modifiers, in the order of their usages from 0xE0.
const MODIFIERS: [i32; 8] = [0xA2, 0xA0, 0xA4, 0x5B, 0xA3, 0xA1, 0xA5, 0x5C];

struct State {
    pc: PcReader,
    stop: Arc<AtomicBool>,
    ended: Option<Ended>,
}
thread_local! {
    /// Hooks get no pointer of ours. Windows calls them on the thread that set them.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `read` unless capture is over. True keeps the event from this computer.
fn judge(read: impl FnOnce(&mut PcReader) -> Verdict) -> bool {
    STATE.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else {
            return false;
        };
        let Some(state) = state.as_mut() else {
            return false;
        };
        if state.ended.is_some() || state.stop.load(Ordering::SeqCst) {
            return false;
        }
        match read(&mut state.pc) {
            Verdict::Pass => false,
            Verdict::Take => true,
            Verdict::Stop(why) => {
                state.ended = Some(why);
                // The Escape of the shortcut should do nothing here.
                why == Ended::Shortcut
            }
        }
    })
}

unsafe extern "system" fn on_key(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows passes a valid structure of this type.
        let key = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        let stroke = Stroke {
            virtual_key: key.vkCode,
            scan: key.scanCode,
            extended: key.flags & LLKHF_EXTENDED != 0,
            down: key.flags & LLKHF_UP == 0,
        };
        // Input that NEXUS itself makes here must not travel back.
        if key.dwExtraInfo != OURS && judge(|pc| pc.key(stroke)) {
            return 1;
        }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, data) }
}

unsafe extern "system" fn on_mouse(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows passes a valid structure of this type.
        let mouse = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        let amount = (mouse.mouseData >> 16) as i16;
        let read = |pc: &mut PcReader| match kind as u32 {
            WM_MOUSEMOVE => match pointer() {
                // The pointer stays where it is, so this is how far it would have gone.
                Ok((x, y)) => pc.reader.give(Event::Move {
                    x: f64::from(mouse.pt.x) - x,
                    y: f64::from(mouse.pt.y) - y,
                }),
                Err(_) => Verdict::Stop(Ended::Interrupted),
            },
            WM_MOUSEWHEEL => pc.wheel(0, amount),
            WM_MOUSEHWHEEL => pc.wheel(amount, 0),
            WM_LBUTTONDOWN => pc.reader.button(Button::Left, true),
            WM_LBUTTONUP => pc.reader.button(Button::Left, false),
            WM_RBUTTONDOWN => pc.reader.button(Button::Right, true),
            WM_RBUTTONUP => pc.reader.button(Button::Right, false),
            WM_MBUTTONDOWN => pc.reader.button(Button::Middle, true),
            WM_MBUTTONUP => pc.reader.button(Button::Middle, false),
            // Further buttons have no counterpart, and must not act here either.
            _ => Verdict::Take,
        };
        if mouse.dwExtraInfo != OURS && judge(read) {
            return 1;
        }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, data) }
}

/// Gives the keyboard or mouse back when dropped, even during a panic.
pub(crate) struct Hook(HHOOK);
impl Hook {
    pub(crate) fn set(kind: i32, run: HOOKPROC) -> Option<Self> {
        // SAFETY: a null name means this program, and `run` fits the kind. The result is checked.
        let hook = unsafe { SetWindowsHookExW(kind, run, GetModuleHandleW(std::ptr::null()), 0) };
        (!hook.is_null()).then_some(Self(hook))
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: set above and removed once.
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

/// Captures until dropped. Dropping waits until this computer has its keyboard and mouse back.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// `give` gets every event and returns false when it cannot take more. It must not wait:
    /// Windows holds up all input meanwhile. `ended` runs when capture stops by itself.
    pub fn start(
        give: impl FnMut(Event) -> bool + Send + 'static,
        ended: impl FnOnce(Ended) + Send + 'static,
    ) -> Result<Self, String> {
        if screen_locked() {
            return Err(Ended::Locked.to_string());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let state = State {
                pc: PcReader {
                    reader: Reader::new(give),
                    // SAFETY: takes a plain value. The top bit says that the key is down.
                    modifiers: (0xE0..)
                        .zip(MODIFIERS)
                        .filter(|(_, key)| unsafe { GetAsyncKeyState(*key) } < 0)
                        .map(|(usage, _)| usage)
                        .collect(),
                },
                stop: flag,
                ended: None,
            };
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
            _ => Err("Windows did not let NEXUS use the keyboard and mouse".into()),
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

/// Whether Windows shows a screen of its own, such as the one after Control, Alt and Delete
/// or a request for an administrator. Hooks see nothing there, not even keys being released.
fn windows_took_over() -> bool {
    // SAFETY: plain values. The handle is checked and closed once.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return true;
        }
        CloseDesktop(desktop);
        false
    }
}

fn capture(state: State, ready: &mpsc::Sender<bool>) -> Option<Ended> {
    let stop = state.stop.clone();
    // At the edge of a display the pointer could go no further, and neither could the count.
    let before = pointer().ok();
    if let Some(Area([left, top, right, bottom])) = before.and_then(|(x, y)| display_at(x, y)) {
        // SAFETY: plain values.
        unsafe { SetCursorPos(left + (right - left) / 2, top + (bottom - top) / 2) };
    }
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    let hooks = Hook::set(WH_KEYBOARD_LL, Some(on_key))
        .and_then(|keyboard| Some((keyboard, Hook::set(WH_MOUSE_LL, Some(on_mouse))?)));
    let _ = ready.send(hooks.is_some());
    let mut ended = None;
    let mut checked = Instant::now();
    while hooks.is_some() && ended.is_none() && !stop.load(Ordering::SeqCst) {
        let mut message = MSG::default();
        // SAFETY: no handles are passed and `message` is valid to write. Windows calls the
        // hooks inside these functions, while nothing here borrows the state.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                0,
                std::ptr::null(),
                LOOK,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
        ended = STATE.with(|slot| slot.borrow().as_ref().and_then(|state| state.ended));
        if ended.is_none() && checked.elapsed() >= CHECK {
            checked = Instant::now();
            if screen_locked() {
                ended = Some(Ended::Locked);
            } else if windows_took_over() {
                ended = Some(Ended::Interrupted);
            }
        }
    }
    drop(hooks);
    STATE.with(|slot| slot.borrow_mut().take());
    if let Some((x, y)) = before {
        // SAFETY: plain values.
        unsafe { SetCursorPos(x as i32, y as i32) };
    }
    ended
}
