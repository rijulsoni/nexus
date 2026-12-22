//! Carries out shared keyboard and mouse input on Windows. Windows keeps input away from
//! programs that run as administrator, unless NEXUS does too, and from its own prompts.
use crate::pc::{scan_of, Area, STEP_PER_PIXEL};
use nexus_control::{Button, Injector, Press};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    UI::{
        Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
            KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
            MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_PAUSE,
        },
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
};

/// Marks the input made here, so that capture on this computer leaves it alone.
pub(crate) const OURS: usize = 0x4E45_5855;
/// How long Windows may still report where the pointer was before our last movement.
const SETTLE: Duration = Duration::from_millis(60);
const PAUSE: u32 = 0x48;

/// Controls this computer. Needs no permission.
#[derive(Default)]
pub struct WindowsInjector {
    sent: Option<((f64, f64), Instant)>,
    /// Parts of a wheel unit left over from scrolling.
    rest: (f64, f64),
}

fn send(input: INPUT) -> Result<(), String> {
    // SAFETY: one valid input of the size given.
    if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } == 1 {
        Ok(())
    } else {
        Err("Windows did not accept the input. One of its own prompts may be open".into())
    }
}

fn mouse(flags: u32, x: i32, y: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    }
}

/// Absent for keys that a PC does not have.
fn keyboard(usage: u32, down: bool) -> Option<INPUT> {
    let (virtual_key, scan, mut flags) = if usage == PAUSE {
        (VK_PAUSE, 0, 0)
    } else {
        let scan = scan_of(usage)?;
        let prefix = if scan.extended {
            KEYEVENTF_EXTENDEDKEY
        } else {
            0
        };
        (0, scan.code, KEYEVENTF_SCANCODE | prefix)
    };
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    Some(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    })
}

/// The display closest to a place.
pub(crate) fn display_at(x: f64, y: f64) -> Option<Area> {
    let at = POINT {
        x: x.floor() as i32,
        y: y.floor() as i32,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` states its size and is valid to write. A bad display only makes it fail.
    let found = unsafe {
        let display = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(display, &mut info)
    };
    let area = info.rcMonitor;
    (found != 0).then_some(Area([area.left, area.top, area.right, area.bottom]))
}

pub(crate) fn pointer() -> Result<(f64, f64), String> {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: `at` is valid to write.
    if unsafe { GetCursorPos(&mut at) } == 0 {
        return Err("Windows did not say where the pointer is".into());
    }
    Ok((at.x.into(), at.y.into()))
}

fn all_displays() -> Area {
    // SAFETY: takes plain values and only reads settings.
    let metric = |which| unsafe { GetSystemMetrics(which) };
    let (left, top) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
    Area([
        left,
        top,
        left + metric(SM_CXVIRTUALSCREEN),
        top + metric(SM_CYVIRTUALSCREEN),
    ])
}

impl Injector for WindowsInjector {
    fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
        let from = match self.sent {
            Some((at, time)) if time.elapsed() < SETTLE => at,
            _ => pointer()?,
        };
        let (x, y) = (from.0 + x, from.1 + y);
        let at = display_at(x, y).map_or((x, y), |display| display.nearest(x, y));
        // Relative movement would be accelerated a second time, on top of the other computer.
        let (dx, dy) = all_displays().absolute(at.0, at.1);
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        send(mouse(flags, dx, dy, 0))?;
        self.sent = Some((at, Instant::now()));
        Ok(())
    }
    fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
        keyboard(usage, press != Press::Up).map_or(Ok(()), send)
    }
    fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
        let flags = match (button, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send(mouse(flags, 0, 0, 0))
    }
    fn wheel(&mut self, x: f64, y: f64) -> Result<(), String> {
        // Windows counts to the right, macOS and the shared unit to the left.
        let right = self.rest.0 - x * STEP_PER_PIXEL;
        let up = self.rest.1 + y * STEP_PER_PIXEL;
        self.rest = (right.fract(), up.fract());
        for (flags, amount) in [(MOUSEEVENTF_HWHEEL, right), (MOUSEEVENTF_WHEEL, up)] {
            if amount.trunc() != 0. {
                send(mouse(flags, 0, 0, amount.trunc() as i32))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! These build inputs and read them back. Nothing is ever sent.
    use super::*;

    #[test]
    fn keys_go_by_position_and_carry_our_mark() {
        for (usage, down, wanted) in [
            (0x04, true, (0, 0x1E, KEYEVENTF_SCANCODE)),
            (
                0x4F,
                false,
                (
                    0,
                    0x4D,
                    KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                ),
            ),
            (PAUSE, true, (VK_PAUSE, 0, 0)),
        ] {
            let input = keyboard(usage, down).unwrap();
            // SAFETY: `keyboard` fills in this member.
            let key = unsafe { input.Anonymous.ki };
            assert_eq!((key.wVk, key.wScan, key.dwFlags), wanted);
            assert_eq!(key.dwExtraInfo, OURS);
        }
        assert!(keyboard(0x66, true).is_none());
    }
}
