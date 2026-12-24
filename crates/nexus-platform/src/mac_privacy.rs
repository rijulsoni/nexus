//! Turns the displays of this Mac black and keeps its keyboard and mouse from doing anything,
//! while another computer uses it. The screen is still drawn, so the other computer sees it: only
//! the last step, from colours to light, gives black. macOS undoes both when the program ends.
use crate::{
    keys::usage_of,
    mac_capture::*,
    mac_input::{active_displays, OURS},
    power, screen_locked,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// For red, green and blue in turn: the least light, the most, and the curve between.
    fn CGSetDisplayTransferByFormula(
        display: u32,
        red_min: f32,
        red_max: f32,
        red_gamma: f32,
        green_min: f32,
        green_max: f32,
        green_gamma: f32,
        blue_min: f32,
        blue_max: f32,
        blue_gamma: f32,
    ) -> i32;
    fn CGGetDisplayTransferByTable(
        display: u32,
        capacity: u32,
        red: *mut f32,
        green: *mut f32,
        blue: *mut f32,
        count: *mut u32,
    ) -> i32;
    fn CGDisplayRestoreColorSyncSettings();
}

/// macOS sets the colours again when a display changes, and in the evening.
const AGAIN: Duration = Duration::from_millis(200);
const LOCKING: Duration = Duration::from_secs(3);

/// Restores the displays when dropped, even during a panic.
struct Black;
impl Black {
    fn darken() -> bool {
        let displays = active_displays();
        !displays.is_empty()
            && displays.into_iter().all(|display| {
                // SAFETY: plain values.
                let set = unsafe {
                    CGSetDisplayTransferByFormula(display, 0., 0., 1., 0., 0., 1., 0., 0., 1.)
                };
                set == 0 && is_dark(display)
            })
    }
}
impl Drop for Black {
    fn drop(&mut self) {
        // SAFETY: takes no argument.
        unsafe { CGDisplayRestoreColorSyncSettings() };
    }
}

fn is_dark(display: u32) -> bool {
    let [mut red, mut green, mut blue] = [[1f32; 1024]; 3];
    let mut count = 0;
    // SAFETY: each table holds as many values as it says.
    let read = unsafe {
        CGGetDisplayTransferByTable(
            display,
            1024,
            red.as_mut_ptr(),
            green.as_mut_ptr(),
            blue.as_mut_ptr(),
            &mut count,
        )
    };
    let dark = |table: &[f32]| table[..count.min(1024) as usize].iter().all(|v| *v < 0.01);
    read == 0 && count > 0 && dark(&red) && dark(&green) && dark(&blue)
}

#[derive(Default)]
struct State {
    /// Someone here pressed the escape shortcut.
    left: bool,
    /// macOS switched the tap off.
    off: bool,
}

extern "C" fn tapped(_: Ref, kind: u32, event: Ref, state: Ref) -> Ref {
    // SAFETY: `state` outlives the tap. Callbacks run only inside the run loop of its thread.
    let state = unsafe { &mut *state.cast::<State>() };
    if !KINDS.contains(&kind) {
        state.off = true;
        return event;
    }
    // SAFETY: macOS passes a valid event.
    let field = |field| unsafe { CGEventGetIntegerValueField(event, field) };
    if field(USER_DATA) == OURS {
        return event;
    }
    // SAFETY: as above.
    let flags = unsafe { CGEventGetFlags(event) };
    if kind == 10 && usage_of(field(CODE) as u16) == Some(ESCAPE) && flags & SHORTCUT == SHORTCUT {
        state.left = true;
    }
    std::ptr::null_mut()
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
    /// `left` runs when someone here pressed Control, Option and Escape. This Mac is locked first,
    /// so that they do not get what was open.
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

/// True when someone here ended it.
fn hide(stop: &AtomicBool, ready: &mpsc::Sender<Result<(), String>>) -> bool {
    let mut state = State::default();
    let Some(tap) = Tap::first(tapped, std::ptr::from_mut(&mut state).cast()) else {
        let _ = ready.send(Err(
            "macOS does not let NEXUS hold back the keyboard there".into()
        ));
        return false;
    };
    let black = Black;
    if !Black::darken() {
        let _ = ready.send(Err("macOS does not let NEXUS turn that screen black".into()));
        return false;
    }
    let _ = ready.send(Ok(()));
    let mut darkened = Instant::now();
    // Since when this Mac is locking, because someone here pressed the shortcut.
    let mut locking: Option<Instant> = None;
    loop {
        // SAFETY: runs callbacks on this thread, which owns `state`.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, LOOK, true) };
        // SAFETY: the callback writes through a pointer, only during the call above.
        let State { left, off } = unsafe { std::ptr::read_volatile(&state) };
        if off {
            state.off = false;
            tap.enable();
        }
        if stop.load(Ordering::SeqCst) || screen_locked() {
            break;
        }
        // Stays black when it does not lock, and the shortcut can be pressed again.
        if left {
            state.left = false;
            if locking.is_none_or(|since| since.elapsed() > LOCKING) {
                locking = power::lock().is_ok().then(Instant::now);
            }
        }
        if darkened.elapsed() >= AGAIN {
            darkened = Instant::now();
            Black::darken();
        }
    }
    drop((tap, black));
    locking.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Only reads.
    #[test]
    fn a_display_that_is_on_is_not_dark() {
        for display in active_displays() {
            assert!(!is_dark(display));
        }
    }
}
