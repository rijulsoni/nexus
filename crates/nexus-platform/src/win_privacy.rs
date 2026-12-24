//! Turns the displays of this PC black and keeps its keyboard and mouse from doing anything, while
//! another computer uses it. A black window lies over everything. Windows leaves it out of what
//! programs see of the screen, and input goes through it. All of it ends with the program.
use crate::{
    power, screen_locked,
    win_capture::{Hook, LOOK},
    win_input::OURS,
};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows_sys::{
    w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{GetStockObject, BLACK_BRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

/// Other windows can also want to be on top.
const AGAIN: Duration = Duration::from_millis(200);
const LOCKING: Duration = Duration::from_secs(3);
const ESCAPE: u32 = 0x1B;

thread_local! {
    /// Whether Control and Alt are held here, and whether the shortcut was pressed. Windows does
    /// not count keys that are held back.
    static KEYS: Cell<(bool, bool, bool)> = const { Cell::new((false, false, false)) };
}

unsafe extern "system" fn on_key(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows passes a valid structure of this type.
        let key = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if key.dwExtraInfo != OURS {
            let down = key.flags & LLKHF_UP == 0;
            KEYS.set(pressed(KEYS.get(), key.vkCode, down));
            return 1;
        }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, data) }
}
fn pressed(
    (mut control, mut alt, mut left): (bool, bool, bool),
    key: u32,
    down: bool,
) -> (bool, bool, bool) {
    match key {
        0x11 | 0xA2 | 0xA3 => control = down,
        0x12 | 0xA4 | 0xA5 => alt = down,
        ESCAPE if down && control && alt => left = true,
        _ => {}
    }
    (control, alt, left)
}

unsafe extern "system" fn on_mouse(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows passes a valid structure of this type.
        let mouse = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        if mouse.dwExtraInfo != OURS {
            return 1;
        }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, data) }
}

unsafe extern "system" fn on_message(window: HWND, kind: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: passes on what Windows gave.
    unsafe { DefWindowProcW(window, kind, a, b) }
}

/// The black window. Goes away when dropped, even during a panic.
struct Black(HWND);
impl Black {
    fn new() -> Option<Self> {
        let name = w!("NEXUS privacy");
        // SAFETY: the structures are complete and outlive the calls, and results are checked. The
        // window belongs to this thread, which also gets its messages.
        unsafe {
            let program = GetModuleHandleW(std::ptr::null());
            // Fails when it is there from before, which is fine.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: program,
                hbrBackground: GetStockObject(BLACK_BRUSH),
                lpszClassName: name,
                ..Default::default()
            });
            let window = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW,
                name,
                name,
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                program,
                std::ptr::null(),
            );
            if window.is_null() {
                return None;
            }
            let black = Self(window);
            let mut kept_out = 0;
            // Before it is shown, or the other computer would see black too.
            let ready = SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA) != 0
                && SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) != 0
                && GetWindowDisplayAffinity(window, &mut kept_out) != 0
                && kept_out == WDA_EXCLUDEFROMCAPTURE;
            (ready && black.cover()).then_some(black)
        }
    }
    /// Lies over every display, above everything.
    fn cover(&self) -> bool {
        // SAFETY: plain values and a window of this thread.
        unsafe {
            SetWindowPos(
                self.0,
                HWND_TOPMOST,
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ) != 0
        }
    }
}
impl Drop for Black {
    fn drop(&mut self) {
        // SAFETY: made by this thread and destroyed once.
        unsafe { DestroyWindow(self.0) };
    }
}

/// Lasts until dropped.
pub struct Privacy(Arc<AtomicBool>);
impl Drop for Privacy {
    fn drop(&mut self) {
        // Does not wait: whoever drops this may hold what `left` needs.
        self.0.store(true, Ordering::SeqCst);
    }
}
impl Privacy {
    /// `left` runs when someone here pressed Control, Alt and Escape. This PC is locked first, so
    /// that they do not get what was open.
    pub fn start(left: impl FnOnce() + Send + 'static) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let privacy = Self(stop.clone());
        let (ready, started) = mpsc::channel();
        std::thread::spawn(move || {
            if hide(&stop, &ready) {
                left();
            }
        });
        let gone = |_| "the screen there could not be hidden".to_owned();
        started.recv().map_err(gone)??;
        Ok(privacy)
    }
}

/// Lets Windows call the hooks and draw the window.
fn attend() {
    let mut message = MSG::default();
    // SAFETY: no handles are passed and `message` is valid to write.
    unsafe {
        MsgWaitForMultipleObjectsEx(0, std::ptr::null(), LOOK, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&message);
        }
    }
}

/// True when someone here ended it.
fn hide(stop: &AtomicBool, ready: &mpsc::Sender<Result<(), String>>) -> bool {
    let hooks = Hook::set(WH_KEYBOARD_LL, Some(on_key))
        .and_then(|keyboard| Some((keyboard, Hook::set(WH_MOUSE_LL, Some(on_mouse))?)));
    if hooks.is_none() {
        let _ = ready.send(Err(
            "Windows does not let NEXUS hold back the keyboard there".into(),
        ));
        return false;
    }
    let Some(black) = Black::new() else {
        let _ = ready.send(Err(
            "that PC cannot hide its screen. It needs Windows 10 version 2004 or later".into(),
        ));
        return false;
    };
    let _ = ready.send(Ok(()));
    let mut covered = Instant::now();
    // Since when this PC is locking, because someone here pressed the shortcut.
    let mut locking: Option<Instant> = None;
    loop {
        attend();
        if stop.load(Ordering::SeqCst) || screen_locked() {
            break;
        }
        // Stays black when it does not lock, and the shortcut can be pressed again.
        let (control, alt, left) = KEYS.get();
        if left {
            KEYS.set((control, alt, false));
            if locking.is_none_or(|since| since.elapsed() > LOCKING) {
                locking = power::lock().is_ok().then(Instant::now);
            }
        }
        if covered.elapsed() >= AGAIN {
            covered = Instant::now();
            black.cover();
        }
    }
    drop((hooks, black));
    locking.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_whole_shortcut_ends_it() {
        let press = |keys: &[(u32, bool)]| {
            keys.iter()
                .fold((false, false, false), |now, (key, down)| {
                    pressed(now, *key, *down)
                })
                .2
        };
        assert!(press(&[(0xA2, true), (0xA4, true), (ESCAPE, true)]));
        assert!(!press(&[(0xA2, true), (ESCAPE, true)]));
        assert!(!press(&[
            (0xA2, true),
            (0xA4, true),
            (0xA2, false),
            (ESCAPE, true)
        ]));
    }
}
