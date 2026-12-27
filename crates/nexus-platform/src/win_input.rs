//! Carries out shared keyboard and mouse input on Windows. Windows keeps input away from
//! programs that run as administrator, unless NEXUS does too, and from its own prompts.
use crate::edge::{touching, way_in, Screen};
use crate::pc::{scan_of, Area, STEP_PER_PIXEL};
use crate::{video::EXTRA, win_extra};
use nexus_control::{Button, Injector, Press, Side};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{LPARAM, POINT, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
            KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE,
            MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
            MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
            MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_PAUSE,
        },
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, SetCursorPos, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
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

/// Half a character, for some of them. Windows puts the halves together.
fn letter_unit(unit: u16, down: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if down { 0 } else { KEYEVENTF_KEYUP },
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

/// Where the pointer is, and whether a mouse button is down.
pub(crate) fn pointer_now() -> (Option<(f64, f64)>, bool) {
    // SAFETY: plain values: the left, right and middle button. The top bit says it is down.
    let down = [1, 2, 4]
        .into_iter()
        .any(|key| unsafe { GetAsyncKeyState(key) } < 0);
    (pointer().ok(), down)
}

/// Where the pointer is on the display that a viewer means with this number, both from 0 to 1.
pub fn pointer_on(number: u8) -> Option<(f64, f64)> {
    let (left, top) = numbered(number)?;
    let Area([_, _, right, bottom]) = display_at(left, top)?;
    let (x, y) = pointer().ok()?;
    let (x, y) = (
        (x - left) / (f64::from(right) - left),
        (y - top) / (f64::from(bottom) - top),
    );
    ((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)).then_some((x, y))
}

pub(crate) fn place_pointer(x: f64, y: f64) {
    // SAFETY: plain values.
    unsafe { SetCursorPos(x as i32, y as i32) };
}

pub(crate) fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, area: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: Windows passes a valid area, and `list` is the vector below, which nothing
        // else uses meanwhile.
        let (area, list) = unsafe { (&*area, &mut *(list as *mut Vec<Screen>)) };
        list.push(Screen {
            left: area.left.into(),
            top: area.top.into(),
            right: area.right.into(),
            bottom: area.bottom.into(),
        });
        1
    }
    let mut list: Vec<Screen> = Vec::new();
    // SAFETY: no device or area limits the search, and the callback runs before this returns.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(add),
            &raw mut list as LPARAM,
        )
    };
    list
}

/// Where the display with that number begins, or the main one if there is none. The main one, which
/// begins at 0, 0, is the first.
pub(crate) fn numbered(number: u8) -> Option<(f64, f64)> {
    let extra = win_extra::place();
    if number == EXTRA && extra.is_some() {
        return extra;
    }
    let mut all = ordinary(extra);
    all.sort_by(|a, b| {
        let main = |at: &(f64, f64)| *at != (0., 0.);
        main(a)
            .cmp(&main(b))
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    all.get(usize::from(number)).or(all.first()).copied()
}

/// Where the displays begin that have a number. The extra one only has one if it is all there is.
fn ordinary(extra: Option<(f64, f64)>) -> Vec<(f64, f64)> {
    let mut all: Vec<_> = screens().iter().map(|one| (one.left, one.top)).collect();
    if all.len() > 1 {
        all.retain(|place| Some(*place) != extra);
    }
    all
}
pub(crate) fn display_count() -> usize {
    ordinary(win_extra::place()).len()
}

/// Goes to a place on the display with this number, from 0 to 1. Windows knows by itself whether a
/// button is held. Returns where that is.
pub fn point_on(number: u8, x: f64, y: f64, _held: bool) -> Result<(f64, f64), String> {
    let mut windows = WindowsInjector::default();
    windows.point(number, x, y)?;
    windows.at()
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

impl WindowsInjector {
    fn place(&mut self, at: (f64, f64)) -> Result<(), String> {
        // Relative movement would be accelerated a second time, on top of the other computer.
        let (dx, dy) = all_displays().absolute(at.0, at.1);
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        send(mouse(flags, dx, dy, 0))?;
        self.sent = Some((at, Instant::now()));
        Ok(())
    }
    fn at(&self) -> Result<(f64, f64), String> {
        match self.sent {
            Some((at, time)) if time.elapsed() < SETTLE => Ok(at),
            _ => pointer(),
        }
    }
}

impl Injector for WindowsInjector {
    fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
        let from = self.at()?;
        let (x, y) = (from.0 + x, from.1 + y);
        let at = display_at(x, y).map_or((x, y), |display| display.nearest(x, y));
        self.place(at)
    }
    fn edge(&mut self, side: Side) -> Option<f64> {
        touching(side, self.at().ok()?, &screens())
    }
    fn enter(&mut self, side: Side, height: f64) -> Result<(), String> {
        self.place(way_in(side, height, &screens()).ok_or("no display is on")?)
    }
    fn point(&mut self, display: u8, x: f64, y: f64) -> Result<(), String> {
        let (left, top) = numbered(display).ok_or("no display is on")?;
        let area = display_at(left, top).ok_or("no display is on")?;
        let Area([_, _, right, bottom]) = area;
        let (width, height) = (f64::from(right) - left, f64::from(bottom) - top);
        self.place(area.nearest(left + x * width, top + y * height))
    }
    fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
        keyboard(usage, press != Press::Up).map_or(Ok(()), send)
    }
    fn letter(&mut self, letter: char) -> Result<(), String> {
        for unit in letter.encode_utf16(&mut [0; 2]) {
            send(letter_unit(*unit, true))?;
            send(letter_unit(*unit, false))?;
        }
        Ok(())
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
        // SAFETY: `letter_unit` fills in this member.
        let key = unsafe { letter_unit(0xE9, false).Anonymous.ki };
        let flags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
        assert_eq!((key.wVk, key.wScan, key.dwFlags), (0, 0xE9, flags));
        assert_eq!(key.dwExtraInfo, OURS);
    }
}
