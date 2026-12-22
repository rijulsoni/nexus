//! Which macOS key sits where a USB HID usage says. Both name positions, not letters, so
//! this does not depend on the keyboard layout.

/// The virtual key code, absent for keys that a Mac does not have.
pub fn mac_code(usage: u32) -> Option<u16> {
    #[rustfmt::skip]
    const FROM_A: [u16; 0x65 - 0x04 + 1] = [
        // a to z
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
        // 1 to 0
        18, 19, 20, 21, 23, 22, 26, 28, 25, 29,
        // Return, Escape, Backspace, Tab, Space
        36, 53, 51, 48, 49,
        // - = [ ] \ and its other place, ; ' ` , . / Caps Lock
        27, 24, 33, 30, 42, 42, 41, 39, 50, 43, 47, 44, 57,
        // F1 to F12
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111,
        // Print Screen, Scroll Lock and Pause sit where a Mac has F13 to F15
        105, 107, 113,
        // Insert, Home, Page Up, Delete, End, Page Down
        114, 115, 116, 117, 119, 121,
        // Right, Left, Down, Up
        124, 123, 125, 126,
        // Keypad: Num Lock / * - + Enter, 1 to 9, 0 and the point
        71, 75, 67, 78, 69, 76, 83, 84, 85, 86, 87, 88, 89, 91, 92, 82, 65,
        // The extra key next to the left Shift, and Menu
        10, 110,
    ];
    Some(match usage {
        0x04..=0x65 => FROM_A[(usage - 0x04) as usize],
        0x67 => 81,
        0x68..=0x6F => [105, 107, 113, 106, 64, 79, 80, 90][(usage - 0x68) as usize],
        // Left Control, Shift, Option, Command, then the right ones
        0xE0..=0xE7 => [59, 56, 58, 55, 62, 60, 61, 54][(usage - 0xE0) as usize],
        _ => return None,
    })
}

/// The other way round. Where two keys share a code, the one a Mac keyboard has.
pub fn usage_of(code: u16) -> Option<u32> {
    let common = (0x68..=0x6F).chain(0x04..=0xE7);
    common
        .into_iter()
        .find(|usage| mac_code(*usage) == Some(code))
}

const CONTROL: u64 = 0x4_0000;
const SHIFT: u64 = 0x2_0000;
const OPTION: u64 = 0x8_0000;
const COMMAND: u64 = 0x10_0000;
const KEYPAD: u64 = 0x20_0000;
const FUNCTION: u64 = 0x80_0000;

/// What a held modifier adds to every event: its kind, and which of the two it is.
pub fn modifier(usage: u32) -> Option<u64> {
    Some(match usage {
        0xE0 => CONTROL | 0x1,
        0xE1 => SHIFT | 0x2,
        0xE2 => OPTION | 0x20,
        0xE3 => COMMAND | 0x8,
        0xE4 => CONTROL | 0x2000,
        0xE5 => SHIFT | 0x4,
        0xE6 => OPTION | 0x40,
        0xE7 => COMMAND | 0x10,
        _ => return None,
    })
}

/// What a real keyboard adds for some keys. System shortcuts such as Control and an arrow
/// are only recognised with it.
pub fn extra(usage: u32) -> u64 {
    match usage {
        0x4F..=0x52 => KEYPAD | FUNCTION,
        0x3A..=0x4E | 0x68..=0x6F => FUNCTION,
        0x53..=0x63 | 0x67 => KEYPAD,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_known_keys_are_in_place() {
        for (usage, code) in [
            (0x04, 0),   // A
            (0x1D, 6),   // Z
            (0x1E, 18),  // 1
            (0x27, 29),  // 0
            (0x28, 36),  // Return
            (0x2C, 49),  // Space
            (0x38, 44),  // /
            (0x39, 57),  // Caps Lock
            (0x3A, 122), // F1
            (0x45, 111), // F12
            (0x4C, 117), // forward delete
            (0x4F, 124), // Right
            (0x52, 126), // Up
            (0x58, 76),  // keypad Enter
            (0x62, 82),  // keypad 0
            (0x65, 110), // Menu
            (0xE3, 55),  // left Command
            (0xE7, 54),  // right Command
        ] {
            assert_eq!(mac_code(usage), Some(code), "{usage:#x}");
        }
        assert_eq!(mac_code(0x66), None);
    }

    #[test]
    fn no_two_keys_share_a_code_except_the_known_doubles() {
        let mut seen = std::collections::BTreeMap::<u16, Vec<u32>>::new();
        for usage in 0x04..=0xE7 {
            if let Some(code) = mac_code(usage) {
                seen.entry(code).or_default().push(usage);
            }
        }
        let doubles: Vec<_> = seen.into_values().filter(|all| all.len() > 1).collect();
        assert_eq!(
            doubles,
            [
                vec![0x31, 0x32],
                vec![0x46, 0x68],
                vec![0x47, 0x69],
                vec![0x48, 0x6A]
            ]
        );
    }
}
