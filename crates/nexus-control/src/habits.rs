//! Lets people keep their own shortcuts on the other kind of computer: Control + C from a PC
//! arrives on a Mac as Command + C, and the other way round. Letters stay where they are.
use crate::{Button, Injector, Press, Side};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
}
impl System {
    pub fn here() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Mac)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else {
            None
        }
    }
    pub fn number(self) -> u32 {
        self as u32 + 1
    }
    /// Absent for zero, which versions before this one send.
    pub fn from_number(number: u32) -> Option<Self> {
        [Self::Mac, Self::Windows]
            .into_iter()
            .find(|system| system.number() == number)
    }
}

const CONTROL: u32 = 0xE0;
const SHIFT: u32 = 0xE1;
/// Option on a Mac.
const ALT: u32 = 0xE2;
/// Command on a Mac, the Windows key on a PC.
const COMMAND: u32 = 0xE3;
/// From a left modifier to the right one.
const RIGHT: u32 = 4;

const Q: u32 = 0x14;
const Y: u32 = 0x1C;
const Z: u32 = 0x1D;
const BACKSPACE: u32 = 0x2A;
const TAB: u32 = 0x2B;
const SPACE: u32 = 0x2C;
const F4: u32 = 0x3D;
const HOME: u32 = 0x4A;
const DELETE: u32 = 0x4C;
const END: u32 = 0x4D;
const RIGHT_ARROW: u32 = 0x4F;
const LEFT_ARROW: u32 = 0x50;
const DOWN_ARROW: u32 = 0x51;
const UP_ARROW: u32 = 0x52;

fn is_modifier(usage: u32) -> bool {
    (CONTROL..=COMMAND + RIGHT).contains(&usage)
}
fn is_shift(usage: u32) -> bool {
    usage == SHIFT || usage == SHIFT + RIGHT
}

/// Modifiers, and the key that goes with them.
type Chord = (&'static [u32], u32);

/// Shortcuts that differ in more than the modifier. The held modifiers must be exactly these.
/// Shift is not named and stays as it is.
fn special(from: System, held: &[u32], key: u32) -> Option<Chord> {
    Some(match (from, held, key) {
        (System::Windows, [ALT], TAB) => (&[COMMAND], TAB),
        (System::Windows, [ALT], F4) => (&[COMMAND], Q),
        (System::Windows, [CONTROL], TAB) => (&[CONTROL], TAB),
        (System::Windows, [CONTROL], LEFT_ARROW | RIGHT_ARROW | BACKSPACE | DELETE) => {
            (&[ALT], key)
        }
        (System::Windows, [CONTROL], HOME) => (&[COMMAND], UP_ARROW),
        (System::Windows, [CONTROL], END) => (&[COMMAND], DOWN_ARROW),
        (System::Windows, [], HOME) => (&[COMMAND], LEFT_ARROW),
        (System::Windows, [], END) => (&[COMMAND], RIGHT_ARROW),
        (System::Windows, [CONTROL], Y) => (&[COMMAND, SHIFT], Z),

        (System::Mac, [COMMAND], TAB) => (&[ALT], TAB),
        (System::Mac, [COMMAND], Q) => (&[ALT], F4),
        // Opens Start, where one can type to search.
        (System::Mac, [COMMAND], SPACE) => (&[], COMMAND),
        (System::Mac, [COMMAND], LEFT_ARROW) => (&[], HOME),
        (System::Mac, [COMMAND], RIGHT_ARROW) => (&[], END),
        (System::Mac, [COMMAND], UP_ARROW) => (&[CONTROL], HOME),
        (System::Mac, [COMMAND], DOWN_ARROW) => (&[CONTROL], END),
        (System::Mac, [ALT], LEFT_ARROW | RIGHT_ARROW | BACKSPACE | DELETE) => (&[CONTROL], key),
        // From one desktop to the next.
        (System::Mac, [CONTROL], LEFT_ARROW | RIGHT_ARROW) => (&[CONTROL, COMMAND], key),
        _ => return None,
    })
}

/// What a modifier becomes when nothing special applies.
fn plain(from: System, usage: u32) -> u32 {
    let right = if usage >= CONTROL + RIGHT { RIGHT } else { 0 };
    right
        + match (from, usage - right) {
            (System::Windows, CONTROL) => COMMAND,
            // Still reaches Control on the Mac, which its Terminal needs.
            (System::Windows, COMMAND) => CONTROL,
            // Control stays too, so that both work on the PC.
            (System::Mac, COMMAND) => CONTROL,
            (_, other) => other,
        }
}

/// An injector that first translates shortcuts, if the two computers differ.
pub struct Habits<I> {
    inner: I,
    from: Option<System>,
    /// The modifiers held on the controlling computer.
    held: BTreeSet<u32>,
    /// The modifiers held on this one.
    out: BTreeSet<u32>,
    /// What each other held key was turned into. It is released as that, whatever changed since.
    keys: BTreeMap<u32, u32>,
}

impl<I: Injector> Habits<I> {
    pub fn new(inner: I, from: Option<System>, here: Option<System>) -> Self {
        Self {
            inner,
            from: from.filter(|from| here.is_some_and(|here| here != *from)),
            held: BTreeSet::new(),
            out: BTreeSet::new(),
            keys: BTreeMap::new(),
        }
    }

    fn shifts(&self) -> impl Iterator<Item = u32> + '_ {
        self.held.iter().copied().filter(|usage| is_shift(*usage))
    }

    /// No other modifier is held that a shortcut could still go on with.
    fn only_shift(&self) -> bool {
        self.held.iter().all(|usage| is_shift(*usage))
    }

    /// Hold exactly these modifiers. One failure must not keep the others pressed.
    fn hold(&mut self, wanted: BTreeSet<u32>) -> Result<(), String> {
        let mut result = Ok(());
        // Pressing comes first: Alt or the Windows key alone would open a menu when released.
        for usage in &wanted - &self.out {
            self.out.insert(usage);
            result = result.and(self.inner.key(usage, Press::Down));
        }
        for usage in &self.out - &wanted {
            let released = self.inner.key(usage, Press::Up);
            if released.is_ok() {
                self.out.remove(&usage);
            }
            result = result.and(released);
        }
        result
    }

    fn hold_plain(&mut self, from: System) -> Result<(), String> {
        self.hold(self.held.iter().map(|usage| plain(from, *usage)).collect())
    }

    fn modifier(&mut self, from: System, usage: u32, press: Press) -> Result<(), String> {
        match press {
            Press::Repeat => return Ok(()),
            Press::Down => self.held.insert(usage),
            Press::Up => self.held.remove(&usage),
        };
        if is_shift(usage) && !self.only_shift() {
            // Keeps the others, so that Shift goes backwards while switching between apps.
            let others = self.out.iter().copied().filter(|usage| !is_shift(*usage));
            return self.hold(others.chain(self.shifts()).collect());
        }
        self.hold_plain(from)
    }

    fn other(&mut self, from: System, usage: u32, press: Press) -> Result<(), String> {
        if let (Press::Up | Press::Repeat, Some(key)) = (press, self.keys.get(&usage).copied()) {
            self.inner.key(key, press)?;
            if press == Press::Up {
                self.keys.remove(&usage);
                // Home alone needs Command, which nothing else would release.
                if self.only_shift() {
                    self.hold_plain(from)?;
                }
            }
            return Ok(());
        }
        let kinds: BTreeSet<u32> = self
            .held
            .iter()
            .filter(|usage| !is_shift(**usage))
            .map(|usage| {
                if *usage >= CONTROL + RIGHT {
                    usage - RIGHT
                } else {
                    *usage
                }
            })
            .collect();
        let kinds: Vec<u32> = kinds.into_iter().collect();
        let shift = self.shifts().next().is_some();
        let key = if from == System::Mac && kinds == [COMMAND] && shift && usage == Z {
            self.hold([CONTROL].into())?;
            Y
        } else if let Some((modifiers, key)) = special(from, &kinds, usage) {
            self.hold(modifiers.iter().copied().chain(self.shifts()).collect())?;
            key
        } else {
            self.hold_plain(from)?;
            usage
        };
        self.keys.insert(usage, key);
        self.inner.key(key, Press::Down)
    }
}

impl<I: Injector> Injector for Habits<I> {
    fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
        match self.from {
            None => self.inner.key(usage, press),
            Some(from) if is_modifier(usage) => self.modifier(from, usage, press),
            Some(from) => self.other(from, usage, press),
        }
    }
    fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
        if let (Some(from), true) = (self.from, down) {
            self.hold_plain(from)?;
        }
        self.inner.button(button, down)
    }
    fn letter(&mut self, letter: char) -> Result<(), String> {
        self.inner.letter(letter)
    }
    fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
        self.inner.motion(x, y)
    }
    fn wheel(&mut self, x: f64, y: f64) -> Result<(), String> {
        self.inner.wheel(x, y)
    }
    fn edge(&mut self, side: Side) -> Option<f64> {
        self.inner.edge(side)
    }
    fn enter(&mut self, side: Side, height: f64) -> Result<(), String> {
        self.inner.enter(side, height)
    }
    fn point(&mut self, display: u8, x: f64, y: f64) -> Result<(), String> {
        self.inner.point(display, x, y)
    }
    fn left(&mut self) {
        self.inner.left()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const A: u32 = 0x04;
    const ESCAPE: u32 = 0x29;

    #[derive(Clone, Default)]
    struct Keys(Arc<Mutex<Vec<(u32, bool)>>>);
    impl Injector for Keys {
        fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
            self.0.lock().unwrap().push((usage, press != Press::Up));
            Ok(())
        }
        fn button(&mut self, _: Button, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn letter(&mut self, _: char) -> Result<(), String> {
            Ok(())
        }
        fn motion(&mut self, _: f64, _: f64) -> Result<(), String> {
            Ok(())
        }
        fn wheel(&mut self, _: f64, _: f64) -> Result<(), String> {
            Ok(())
        }
        fn edge(&mut self, _: Side) -> Option<f64> {
            None
        }
        fn enter(&mut self, _: Side, _: f64) -> Result<(), String> {
            Ok(())
        }
        fn point(&mut self, _: u8, _: f64, _: f64) -> Result<(), String> {
            Ok(())
        }
    }

    /// The modifiers and the key that are down when the last of `chord` is pressed.
    fn arrives(from: System, chord: &[u32]) -> Vec<u32> {
        let here = match from {
            System::Mac => System::Windows,
            System::Windows => System::Mac,
        };
        let log = Keys::default();
        let mut habits = Habits::new(log.clone(), Some(from), Some(here));
        for usage in chord {
            habits.key(*usage, Press::Down).unwrap();
        }
        let down = |log: &Keys| {
            let mut down = BTreeSet::new();
            for (usage, pressed) in log.0.lock().unwrap().iter() {
                if *pressed {
                    down.insert(*usage);
                } else {
                    assert!(down.remove(usage), "{usage:#x} was not down");
                }
            }
            down
        };
        let result = down(&log).into_iter().collect();
        // As a lease does when it ends, with the modifiers first.
        for usage in chord.iter().collect::<BTreeSet<_>>().into_iter().rev() {
            habits.key(*usage, Press::Up).unwrap();
        }
        assert!(down(&log).is_empty(), "{chord:x?} left something held");
        result
    }

    #[test]
    fn shortcuts_arrive_as_the_other_system_knows_them() {
        use System::{Mac, Windows};
        for (from, chord, wanted) in [
            (Windows, &[CONTROL, A][..], &[A, COMMAND][..]),
            (Windows, &[CONTROL + RIGHT, A], &[A, COMMAND + RIGHT]),
            (Windows, &[CONTROL, SHIFT, Z], &[Z, SHIFT, COMMAND]),
            (Windows, &[CONTROL, Y], &[Z, SHIFT, COMMAND]),
            (Windows, &[COMMAND, A], &[A, CONTROL]),
            (Windows, &[ALT, TAB], &[TAB, COMMAND]),
            (Windows, &[CONTROL, TAB], &[TAB, CONTROL]),
            (
                Windows,
                &[CONTROL, SHIFT, LEFT_ARROW],
                &[LEFT_ARROW, SHIFT, ALT],
            ),
            (Windows, &[SHIFT, END], &[RIGHT_ARROW, SHIFT, COMMAND]),
            (Windows, &[END], &[RIGHT_ARROW, COMMAND]),
            (Windows, &[SHIFT, A], &[A, SHIFT]),
            (Mac, &[COMMAND, A], &[A, CONTROL]),
            (Mac, &[CONTROL, A], &[A, CONTROL]),
            (Mac, &[COMMAND, SHIFT, Z], &[Y, CONTROL]),
            (Mac, &[COMMAND, TAB], &[TAB, ALT]),
            (Mac, &[COMMAND, Q], &[F4, ALT]),
            (Mac, &[COMMAND, SPACE], &[COMMAND]),
            (Mac, &[COMMAND, SHIFT, LEFT_ARROW], &[HOME, SHIFT]),
            (Mac, &[ALT, BACKSPACE], &[BACKSPACE, CONTROL]),
            (Mac, &[A], &[A]),
            // What the viewer offers to press: Spotlight, Mission Control and Force Quit, and on a
            // PC the switcher that stays open and the Task Manager.
            (Windows, &[CONTROL, SPACE], &[SPACE, COMMAND]),
            (Windows, &[COMMAND, UP_ARROW], &[UP_ARROW, CONTROL]),
            (Windows, &[CONTROL, ALT, ESCAPE], &[ESCAPE, ALT, COMMAND]),
            (Mac, &[CONTROL, ALT, TAB], &[TAB, CONTROL, ALT]),
            (Mac, &[CONTROL, SHIFT, ESCAPE], &[ESCAPE, CONTROL, SHIFT]),
        ] {
            assert_eq!(arrives(from, chord), wanted, "{from:?} {chord:x?}");
        }
    }

    #[test]
    fn switching_between_apps_goes_on_until_alt_is_released() {
        let log = Keys::default();
        let mut habits = Habits::new(log.clone(), Some(System::Windows), Some(System::Mac));
        for (usage, press) in [
            (ALT, Press::Down),
            (TAB, Press::Down),
            (TAB, Press::Up),
            (SHIFT, Press::Down),
            (TAB, Press::Down),
            (TAB, Press::Up),
            (SHIFT, Press::Up),
            (ALT, Press::Up),
        ] {
            habits.key(usage, press).unwrap();
        }
        assert_eq!(
            *log.0.lock().unwrap(),
            [
                (ALT, true),
                (COMMAND, true),
                (ALT, false),
                (TAB, true),
                (TAB, false),
                (SHIFT, true),
                (TAB, true),
                (TAB, false),
                (SHIFT, false),
                (COMMAND, false),
            ]
        );
    }

    #[test]
    fn nothing_changes_between_equal_or_unknown_systems() {
        let mac = Some(System::Mac);
        for (from, here) in [(mac, mac), (None, mac), (mac, None)] {
            let log = Keys::default();
            let mut habits = Habits::new(log.clone(), from, here);
            habits.key(CONTROL, Press::Down).unwrap();
            habits.key(HOME, Press::Down).unwrap();
            assert_eq!(*log.0.lock().unwrap(), [(CONTROL, true), (HOME, true)]);
        }
        assert_eq!(System::from_number(0), None);
    }
}
