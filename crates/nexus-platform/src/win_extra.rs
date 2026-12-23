//! One more display for this PC, shown only on another computer. Only a driver can add one, and
//! NEXUS has none. It uses the one of the free Virtual Display Driver, if the user has installed
//! that, and turns its display on and off like the display settings of Windows do. The driver
//! takes commands too, but reads its settings anew for each, which it does not do reliably.
use crate::{pc::choose, video::Room, win_input::screens};
use std::{
    ptr::{null, null_mut},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplaySettingsExW, CDS_NORESET,
    CDS_UPDATEREGISTRY, DEVMODEW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    DISP_CHANGE_SUCCESSFUL, DM_BITSPERPEL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
    DM_POSITION, ENUM_CURRENT_SETTINGS,
};

/// What the driver calls its displays.
const DRIVER: &str = "Virtual Display Driver";
/// How long Windows may take to turn it on.
const PATIENCE: Duration = Duration::from_secs(5);
/// Asking Windows takes too long to do it for every movement of the pointer.
const FRESH: Duration = Duration::from_millis(500);

/// The name of a display, like `\\.\DISPLAY5`, with the zero at its end.
type Name = [u16; 32];

/// The one that was turned on here and has to be turned off again.
static TURNED_ON: Mutex<Option<Name>> = Mutex::new(None);
/// Where a display begins, if it is on.
type Place = Option<(f64, f64)>;
/// The one of the driver, and when that was asked.
static PLACE: Mutex<Option<(Instant, Place)>> = Mutex::new(None);
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|error| error.into_inner())
}

/// The displays of the driver, and whether each is on.
fn displays() -> Vec<(Name, bool)> {
    let mut found = Vec::new();
    for index in 0.. {
        let mut about = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `about` states its size and is valid to write.
        if unsafe { EnumDisplayDevicesW(null(), index, &mut about, 0) } == 0 {
            break;
        }
        let end = about.DeviceString.iter().position(|unit| *unit == 0);
        let kind = &about.DeviceString[..end.unwrap_or(about.DeviceString.len())];
        if String::from_utf16_lossy(kind) == DRIVER {
            let on = about.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0;
            found.push((about.DeviceName, on));
        }
    }
    found
}

fn settings(name: &Name, which: u32) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: the name ends with a zero, and `mode` states its size and is valid to write.
    (unsafe { EnumDisplaySettingsExW(name.as_ptr(), which, &mut mode, 0) } != 0).then_some(mode)
}

/// Whether the driver is there. Changes nothing.
pub fn can_add_display() -> bool {
    !displays().is_empty()
}

/// Where the display of the driver begins, if it is on.
pub(crate) fn place() -> Place {
    let mut known = lock(&PLACE);
    if let Some((_, place)) = known.filter(|(when, _)| when.elapsed() < FRESH) {
        return place;
    }
    let on = displays().into_iter().find(|(_, on)| *on);
    let place = on
        .and_then(|(name, _)| settings(&name, ENUM_CURRENT_SETTINGS))
        .map(|mode| {
            // SAFETY: for displays, these bytes are the place, and any bytes are valid numbers.
            let at = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
            (f64::from(at.x), f64::from(at.y))
        });
    *known = Some((Instant::now(), place));
    place
}

/// Changes one display. A size of 0 turns it off.
fn change(name: &Name, mode: &DEVMODEW) -> Result<(), i32> {
    // SAFETY: the name ends with a zero, and `mode` states its size. The second call has Windows
    // carry out what the first one noted, as it wants it for turning displays on and off.
    let result = unsafe {
        let flags = CDS_UPDATEREGISTRY | CDS_NORESET;
        match ChangeDisplaySettingsExW(name.as_ptr(), mode, null_mut(), flags, null()) {
            DISP_CHANGE_SUCCESSFUL => {
                ChangeDisplaySettingsExW(null(), null(), null_mut(), 0, null())
            }
            failed => failed,
        }
    };
    *lock(&PLACE) = None;
    (result == DISP_CHANGE_SUCCESSFUL)
        .then_some(())
        .ok_or(result)
}

fn turn_on(name: &Name, room: Room) -> Result<(), String> {
    let modes: Vec<_> = (0..).map_while(|index| settings(name, index)).collect();
    let sizes: Vec<_> = modes
        .iter()
        .map(|mode| (mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency))
        .collect();
    let mut mode = modes[choose(room, &sizes).ok_or("its driver offers no size")?];
    // To the right of all others, so that none of them moves.
    let last = screens()
        .into_iter()
        .max_by(|a, b| a.right.total_cmp(&b.right));
    let (left, top) = last.map_or((0., 0.), |last| (last.right, last.top));
    mode.Anonymous1.Anonymous2.dmPosition.x = left as i32;
    mode.Anonymous1.Anonymous2.dmPosition.y = top as i32;
    mode.dmFields =
        DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_BITSPERPEL;
    change(name, &mode).map_err(|code| format!("Windows answered {code}"))?;
    let until = Instant::now() + PATIENCE;
    while !displays().contains(&(*name, true)) {
        if Instant::now() > until {
            return Err("Windows left it off".into());
        }
        sleep(Duration::from_millis(50));
    }
    *lock(&PLACE) = None;
    Ok(())
}

/// Turns the display off if it was turned on here. Its windows move to another one. Also for when
/// NEXUS ends, because Windows would remember that it is on.
pub fn remove_display() {
    // Held until it is off, so that NEXUS cannot end halfway through.
    let mut turned_on = lock(&TURNED_ON);
    let Some(name) = turned_on.take() else {
        return;
    };
    // The only display left has to stay on.
    if screens().len() < 2 {
        return;
    }
    let mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        dmFields: DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT,
        ..Default::default()
    };
    if let Err(code) = change(&name, &mode) {
        eprintln!("the extra display stays on: Windows answered {code}");
    }
}

/// Is on until dropped. One that was on before stays on and keeps its size.
pub(crate) struct Extra(());
impl Drop for Extra {
    fn drop(&mut self) {
        remove_display();
    }
}
impl Extra {
    pub fn new(room: Room) -> Result<Self, String> {
        let displays = displays();
        if displays.is_empty() {
            return Err("this PC has no Virtual Display Driver".into());
        }
        if displays.iter().any(|(_, on)| *on) {
            return Ok(Self(()));
        }
        // The driver has names for more displays than it has, and only the real ones have sizes.
        let mut reason = String::new();
        for (name, _) in displays {
            // Before, so that one that comes on late is turned off too.
            *lock(&TURNED_ON) = Some(name);
            match turn_on(&name, room) {
                Ok(()) => return Ok(Self(())),
                Err(error) => reason = error,
            }
            remove_display();
        }
        Err(format!("the extra display did not come on: {reason}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads only. Computers without the driver have none of its displays.
    #[test]
    fn asking_for_displays_changes_nothing() {
        let before = screens().len();
        assert_eq!(can_add_display(), !displays().is_empty());
        assert!(place().is_none() || can_add_display());
        assert_eq!(screens().len(), before);
    }
}
