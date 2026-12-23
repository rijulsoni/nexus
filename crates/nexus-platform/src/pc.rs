//! The rules for Windows that need no Windows: which key is which, and where the pointer
//! goes. Kept apart so that they are tested on any computer.
use crate::{
    reader::{Reader, Verdict},
    video::{Room, RATE},
    Ended,
};
use nexus_control::Event;
use std::collections::BTreeSet;

/// A key as keyboards report it: its scan code, and whether the 0xE0 prefix comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Scan {
    pub code: u16,
    pub extended: bool,
}
const E0: u16 = 0xE000;

const PAUSE: u32 = 0x48;
const PRINT: u32 = 0x46;
const ESCAPE: u32 = 0x29;

/// Absent for keys that a PC does not have. Like the usage, it names a position and not a
/// letter, so keyboard layouts do not matter.
pub(crate) fn scan_of(usage: u32) -> Option<Scan> {
    #[rustfmt::skip]
    const FROM_A: [u16; 0x65 - 0x04 + 1] = [
        // a to z
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32,
        0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
        // 1 to 0
        0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B,
        // Return, Escape, Backspace, Tab, Space
        0x1C, 0x01, 0x0E, 0x0F, 0x39,
        // - = [ ] \ and its other place, ; ' ` , . / Caps Lock
        0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3A,
        // F1 to F12
        0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58,
        // Print Screen, Scroll Lock. Pause has no code of its own, see `WindowsInjector`
        E0 | 0x37, 0x46, 0,
        // Insert, Home, Page Up, Delete, End, Page Down
        E0 | 0x52, E0 | 0x47, E0 | 0x49, E0 | 0x53, E0 | 0x4F, E0 | 0x51,
        // Right, Left, Down, Up
        E0 | 0x4D, E0 | 0x4B, E0 | 0x50, E0 | 0x48,
        // Keypad: Num Lock / * - + Enter, 1 to 9, 0 and the point
        0x45, E0 | 0x35, 0x37, 0x4A, 0x4E, E0 | 0x1C,
        0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53,
        // The extra key next to the left Shift, and Menu
        0x56, E0 | 0x5D,
    ];
    let raw = match usage {
        0x04..=0x65 => FROM_A[(usage - 0x04) as usize],
        0x67 => 0x59,
        // F13 to F24
        0x68..=0x72 => 0x64 + (usage - 0x68) as u16,
        0x73 => 0x76,
        // Left Control, Shift, Alt, Windows, then the right ones
        0xE0..=0xE7 => [
            0x1D,
            0x2A,
            0x38,
            E0 | 0x5B,
            E0 | 0x1D,
            0x36,
            E0 | 0x38,
            E0 | 0x5C,
        ][(usage - 0xE0) as usize],
        _ => 0,
    };
    (raw != 0).then_some(Scan {
        code: raw & 0xFF,
        extended: raw & E0 != 0,
    })
}

/// What the keyboard hook reports about one key.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stroke {
    /// The virtual key, needed only where scan codes are ambiguous.
    pub virtual_key: u32,
    pub scan: u32,
    pub extended: bool,
    pub down: bool,
}

fn usage_of(stroke: Stroke) -> Option<u32> {
    match stroke.virtual_key {
        // Together with Control, Pause reports itself as Cancel.
        0x13 | 0x03 => return Some(PAUSE),
        // Together with Alt, it has another scan code.
        0x2C => return Some(PRINT),
        _ => {}
    }
    let find = |extended| {
        let code = stroke.scan as u16;
        (0x04..=0xE7).find(|usage| scan_of(*usage) == Some(Scan { code, extended }))
    };
    // The hook calls the right Shift and Num Lock extended, although keyboards do not. For
    // any other key the prefix matters: with it, the code of B means louder.
    match stroke.scan {
        0x36 | 0x45 => find(false),
        _ => find(stroke.extended),
    }
}

/// Turns what the hooks report into shared events.
pub(crate) struct PcReader {
    pub reader: Reader,
    /// Modifiers that are down, including those from before capture began.
    pub modifiers: BTreeSet<u32>,
}

impl PcReader {
    pub fn key(&mut self, stroke: Stroke) -> Verdict {
        // Windows makes up presses of its own around AltGr and the keypad, and marks them so.
        if stroke.scan > 0xFF {
            return Verdict::Take;
        }
        // Volume, media and browser keys keep working here, as they do on a Mac.
        if (0xA6..=0xB7).contains(&stroke.virtual_key) {
            return Verdict::Pass;
        }
        let Some(usage) = usage_of(stroke) else {
            return Verdict::Take;
        };
        if (0xE0..=0xE7).contains(&usage) {
            if stroke.down {
                self.modifiers.insert(usage);
            } else {
                self.modifiers.remove(&usage);
            }
        }
        let held = |left| self.modifiers.contains(&left) || self.modifiers.contains(&(left + 4));
        // Control and Alt
        if usage == ESCAPE && stroke.down && [0xE0, 0xE2].into_iter().all(held) {
            return Verdict::Stop(Ended::Shortcut);
        }
        self.reader.key(usage, stroke.down)
    }

    /// Windows counts 120 for one step of a wheel, and to the right where macOS counts to the
    /// left. The shared unit is a pixel, of which a step has about 100.
    pub fn wheel(&mut self, right: i16, up: i16) -> Verdict {
        self.reader.give(Event::Wheel {
            x: 0. - f64::from(right) / STEP_PER_PIXEL,
            y: f64::from(up) / STEP_PER_PIXEL,
        })
    }
}
pub(crate) const STEP_PER_PIXEL: f64 = 1.2;

/// Left, top, right and bottom. The last two are just outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area(pub [i32; 4]);

impl Area {
    pub fn nearest(self, x: f64, y: f64) -> (f64, f64) {
        let Area([left, top, right, bottom]) = self;
        (
            x.clamp(left.into(), (right - 1).max(left).into()),
            y.clamp(top.into(), (bottom - 1).max(top).into()),
        )
    }
    /// The place as `SendInput` wants it, from 0 to 65535 across all displays. Rounded up,
    /// because Windows rounds down when it turns this back into a pixel.
    pub fn absolute(self, x: f64, y: f64) -> (i32, i32) {
        let Area([left, top, right, bottom]) = self;
        let scale = |at: f64, start: i32, end: i32| {
            let size = i64::from(end - start).max(1);
            let pixel = (at.floor() as i64 - i64::from(start)).clamp(0, size - 1);
            ((pixel * 65536 + size - 1) / size) as i32
        };
        (scale(x, left, right), scale(y, top, bottom))
    }
}

/// The larger side of what the extra display shows at most. Windows draws it without enlarging
/// anything, so with more pixels everything would be tiny in the window of the viewer.
const READABLE: (u32, u32) = (1920, 1200);

/// Which of these sizes, each with its pictures a second, fills `room` best without being larger.
pub(crate) fn choose((width, height, _): Room, sizes: &[(u32, u32, u32)]) -> Option<usize> {
    let most = (READABLE.0.min(width.into()), READABLE.1.min(height.into()));
    let worth = |&(width, height, rate): &(u32, u32, u32)| {
        let fits = width <= most.0 && height <= most.1;
        let pixels = i64::from(width) * i64::from(height);
        let pace = -i64::from(rate.abs_diff(RATE as u32));
        (fits, if fits { pixels } else { -pixels }, pace)
    };
    let usable = |(_, size): &(usize, &(u32, u32, u32))| size.0 >= 800 && size.1 >= 600;
    let all = sizes.iter().enumerate();
    Some(all.filter(usable).max_by_key(|(_, size)| worth(size))?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::USUAL;

    #[test]
    fn the_extra_display_fits_the_viewer() {
        let sizes = [
            (640, 480, 60),
            (800, 600, 60),
            (1280, 720, 60),
            (1920, 1080, 30),
            (1920, 1080, 60),
            (1920, 1080, 144),
            (2560, 1440, 60),
        ];
        for (room, wanted) in [
            ((1920, 1080, 255), 4),
            // More room does not make everything tiny.
            ((3840, 2400, 255), 4),
            ((1500, 900, 255), 2),
            // Nothing fits, so the smallest one that is of use.
            ((400, 300, 255), 1),
        ] {
            assert_eq!(choose(room, &sizes), Some(wanted), "{room:?}");
        }
        assert_eq!(choose(USUAL, &[(1920, 1080, 60)]), Some(0));
        assert_eq!(choose((1920, 1080, 255), &[(640, 480, 60)]), None);
        assert_eq!(choose((1920, 1080, 255), &[]), None);
    }
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<Event>>>;
    fn reader() -> (PcReader, Seen) {
        let seen = Seen::default();
        let log = seen.clone();
        let reader = Reader::new(move |event| {
            log.lock().unwrap().push(event);
            true
        });
        let modifiers = BTreeSet::new();
        (PcReader { reader, modifiers }, seen)
    }
    fn stroke(virtual_key: u32, scan: u32, extended: bool, down: bool) -> Stroke {
        Stroke {
            virtual_key,
            scan,
            extended,
            down,
        }
    }
    fn usage(virtual_key: u32, scan: u32, extended: bool) -> Option<u32> {
        usage_of(stroke(virtual_key, scan, extended, true))
    }

    #[test]
    fn every_key_comes_back_as_itself() {
        let mut known = 0;
        for wanted in 0x04..=0xE7 {
            let Some(scan) = scan_of(wanted) else {
                continue;
            };
            known += 1;
            // Both places of the backslash share a code.
            let same = if wanted == 0x32 { 0x31 } else { wanted };
            assert_eq!(usage(0, scan.code.into(), scan.extended), Some(same));
        }
        // All 98 up to Menu but Pause, keypad =, twelve more F keys and eight modifiers.
        assert_eq!(known, 97 + 1 + 12 + 8);
        // Every key a Mac can send exists here, but for Pause, which has its own way.
        for usage in 0x04..=0xE7 {
            if crate::keys::mac_code(usage).is_some() && usage != PAUSE {
                assert!(scan_of(usage).is_some(), "{usage:#x}");
            }
        }
        // The power key must never get through.
        assert_eq!(scan_of(0x66), None);
    }

    #[test]
    fn keys_the_hook_reports_oddly_are_recognised() {
        for (virtual_key, scan, extended, wanted) in [
            (0xA1, 0x36, true, 0xE5),   // right Shift
            (0x90, 0x45, true, 0x53),   // Num Lock
            (0x13, 0x45, false, PAUSE), // Pause
            (0x03, 0x46, true, PAUSE),  // Control and Pause
            (0x2C, 0x37, true, PRINT),  // Print Screen
            (0x2C, 0x54, false, PRINT), // Alt and Print Screen
            (0x0D, 0x1C, false, 0x28),  // Return
            (0x0D, 0x1C, true, 0x58),   // keypad Enter
        ] {
            assert_eq!(usage(virtual_key, scan, extended), Some(wanted));
        }
    }

    #[test]
    fn volume_and_media_keys_never_turn_into_letters() {
        let (mut pc, seen) = reader();
        // Mute, quieter, louder, next, previous, stop, play and the calculator.
        for (virtual_key, scan) in [
            (0xAD, 0x20),
            (0xAE, 0x2E),
            (0xAF, 0x30),
            (0xB0, 0x19),
            (0xB1, 0x10),
            (0xB2, 0x24),
            (0xB3, 0x22),
            (0xB7, 0x21),
        ] {
            assert_eq!(usage(virtual_key, scan, true), None);
            let key = stroke(virtual_key, scan, true, true);
            assert_eq!(pc.key(key), Verdict::Pass);
        }
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn made_up_presses_stay_here_and_repeats_go_on() {
        let (mut pc, seen) = reader();
        // AltGr: Windows first claims that the left Control went down.
        assert_eq!(pc.key(stroke(0xA2, 0x21D, false, true)), Verdict::Take);
        assert!(seen.lock().unwrap().is_empty() && pc.modifiers.is_empty());
        for down in [true, true, false] {
            assert_eq!(pc.key(stroke(0xA5, 0x38, true, down)), Verdict::Take);
        }
        let key = |down| Event::Key { usage: 0xE6, down };
        assert_eq!(*seen.lock().unwrap(), [key(true), key(true), key(false)]);
        // The release of a key from before capture belongs to this computer.
        assert_eq!(pc.key(stroke(0x41, 0x1E, false, false)), Verdict::Pass);
    }

    #[test]
    fn the_shortcut_ends_capture_even_with_keys_from_before() {
        let (mut pc, _) = reader();
        let escape = stroke(0x1B, 0x01, false, true);
        assert_eq!(pc.key(escape), Verdict::Take);
        pc.modifiers.insert(0xE0);
        assert_eq!(pc.key(escape), Verdict::Take);
        pc.key(stroke(0xA5, 0x38, true, true));
        assert_eq!(pc.key(escape), Verdict::Stop(Ended::Shortcut));
        pc.key(stroke(0xA2, 0x1D, false, false));
        assert_eq!(pc.key(escape), Verdict::Take);
    }

    #[test]
    fn one_step_of_the_wheel_is_a_hundred_pixels() {
        let (mut pc, seen) = reader();
        pc.wheel(0, 120);
        pc.wheel(60, 0);
        let wheel = |x, y| Event::Wheel { x, y };
        assert_eq!(*seen.lock().unwrap(), [wheel(0., 100.), wheel(-50., 0.)]);
    }

    #[test]
    fn the_pointer_lands_on_the_exact_pixel() {
        // A second display to the left and higher up.
        for area in [Area([0, 0, 1920, 1080]), Area([-2560, -300, 3840, 1440])] {
            let Area([left, top, right, bottom]) = area;
            for x in left..right {
                let (scaled, _) = area.absolute(x.into(), top.into());
                assert!((0..=65535).contains(&scaled));
                let back = (i64::from(scaled) * i64::from(right - left)) >> 16;
                assert_eq!(back as i32 + left, x);
            }
            assert_eq!(
                area.nearest(1e6, -1e6),
                (f64::from(right - 1), f64::from(top))
            );
            assert_eq!(area.nearest(0.5, 0.5), (0.5, 0.5));
            let (_, last) = area.absolute(0., f64::from(bottom + 50));
            assert_eq!(last, area.absolute(0., f64::from(bottom - 1)).1);
        }
    }
}
