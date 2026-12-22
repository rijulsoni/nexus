//! Sharing a keyboard and mouse between two trusted computers: the rules, without any
//! network or operating system. The computer being controlled grants a lease, and every
//! input names it. Ending the lease, for whatever reason, lets go of everything held.
pub mod wire;

use std::collections::BTreeSet;
use wire::{action::What, Action, Motion, Position};

/// Keys are USB HID usages, which name the physical key and not what a layout prints on it.
pub const KEYS: std::ops::RangeInclusive<u32> = 0x04..=0xE7;
const MOST_HELD: usize = 32;
/// Far beyond any real desk, but small enough for exact arithmetic.
const FARTHEST: f64 = 1e9;
const LONGEST_WHEEL: f64 = 10_000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Button {
    Left,
    Right,
    Middle,
}
impl Button {
    fn number(self) -> u32 {
        self as u32 + 1
    }
    fn from_number(number: u32) -> Option<Self> {
        [Self::Left, Self::Right, Self::Middle]
            .into_iter()
            .find(|button| button.number() == number)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    /// The key is still held. Systems do not repeat injected keys by themselves.
    Repeat,
    Up,
}

/// What happened on the computer whose keyboard and mouse are used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Move { x: f64, y: f64 },
    Key { usage: u32, down: bool },
    Button { button: Button, down: bool },
    Wheel { x: f64, y: f64 },
}

/// Acts on the computer being controlled. Tests use a recorder.
pub trait Injector: Send {
    fn motion(&mut self, x: f64, y: f64) -> Result<(), String>;
    fn key(&mut self, usage: u32, press: Press) -> Result<(), String>;
    fn button(&mut self, button: Button, down: bool) -> Result<(), String>;
    fn wheel(&mut self, x: f64, y: f64) -> Result<(), String>;
}

/// The controlling side. Numbers every input and remembers how far the pointer went.
pub struct Sender {
    lease: u64,
    sequence: u64,
    at: Position,
    held: Held,
}

#[derive(Default)]
struct Held {
    keys: BTreeSet<u32>,
    buttons: BTreeSet<Button>,
}

impl Sender {
    pub fn new(lease: u64) -> Self {
        Self {
            lease,
            sequence: 0,
            at: Position::default(),
            held: Held::default(),
        }
    }
    /// Add to the movement that the next message reports.
    pub fn moved(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.at.sequence += 1;
            self.at.x += x;
            self.at.y += y;
        }
    }
    /// Where the pointer is by now. Safe to lose, because each one replaces those before it.
    pub fn motion(&self) -> Motion {
        Motion {
            lease: self.lease,
            at: Some(self.at),
        }
    }
    /// Absent for the release of something that was pressed before the lease began.
    pub fn action(&mut self, event: Event) -> Option<Action> {
        let what = match event {
            Event::Move { x, y } => {
                self.moved(x, y);
                return None;
            }
            Event::Key { usage, down } => {
                if down {
                    self.held.keys.insert(usage);
                } else if !self.held.keys.remove(&usage) {
                    return None;
                }
                What::Key(wire::Key { usage, down })
            }
            Event::Button { button, down } => {
                if down {
                    self.held.buttons.insert(button);
                } else if !self.held.buttons.remove(&button) {
                    return None;
                }
                let number = button.number();
                What::Button(wire::Button { number, down })
            }
            Event::Wheel { x, y } => What::Wheel(wire::Wheel { x, y }),
        };
        Some(self.number(what))
    }
    /// Shows that this side is alive, and repeats the position in case a motion was lost.
    pub fn beat(&mut self) -> Action {
        self.number(What::Beat(wire::Beat {}))
    }
    fn number(&mut self, what: What) -> Action {
        self.sequence += 1;
        Action {
            lease: self.lease,
            sequence: self.sequence,
            at: Some(self.at),
            what: Some(what),
        }
    }
}

/// The right to control this computer. Dropping it releases every key and button.
pub struct Lease<I: Injector> {
    id: u64,
    sequence: u64,
    at: Position,
    held: Held,
    injector: I,
    over: bool,
}

impl<I: Injector> Lease<I> {
    pub fn new(id: u64, injector: I) -> Self {
        Self {
            id,
            sequence: 0,
            at: Position::default(),
            held: Held::default(),
            injector,
            over: false,
        }
    }

    /// Any error is final: the lease has ended and nothing is held any more.
    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        let result = self.try_apply(action);
        if result.is_err() {
            self.end();
        }
        result
    }

    fn try_apply(&mut self, action: Action) -> Result<(), String> {
        if self.over {
            return Err("control has ended".into());
        }
        let expected = action.lease == self.id && action.sequence == self.sequence + 1;
        let (true, Some(at), Some(what)) = (expected, action.at, action.what) else {
            return Err("an input was out of order or belongs to an earlier session".into());
        };
        self.sequence = action.sequence;
        // First, so that a click lands where the pointer was when it was made.
        self.go(at)?;
        match what {
            What::Beat(_) => Ok(()),
            What::Key(key) => self.key(key),
            What::Button(button) => self.button(button),
            What::Wheel(wheel) => {
                let fine = |v: f64| v.is_finite() && v.abs() <= LONGEST_WHEEL;
                if !fine(wheel.x) || !fine(wheel.y) {
                    return Err("impossible scroll".into());
                }
                self.injector.wheel(wheel.x, wheel.y)
            }
        }
    }

    /// Motion may arrive late, twice or never. Whatever is of no use is ignored.
    pub fn motion(&mut self, motion: Motion) -> Result<(), String> {
        let (false, true, Some(at)) = (self.over, motion.lease == self.id, motion.at) else {
            return Ok(());
        };
        let result = self.go(at);
        if result.is_err() {
            self.end();
        }
        result
    }

    fn go(&mut self, at: Position) -> Result<(), String> {
        let fine = |v: f64| v.is_finite() && v.abs() <= FARTHEST;
        if !fine(at.x) || !fine(at.y) {
            return Err("impossible movement".into());
        }
        if at.sequence <= self.at.sequence {
            return Ok(());
        }
        let (x, y) = (at.x - self.at.x, at.y - self.at.y);
        self.at = at;
        if (x, y) == (0., 0.) {
            return Ok(());
        }
        self.injector.motion(x, y)
    }

    fn key(&mut self, wire::Key { usage, down }: wire::Key) -> Result<(), String> {
        if !KEYS.contains(&usage) {
            return Err("unknown key".into());
        }
        let press = match (down, self.held.keys.contains(&usage)) {
            (true, true) => Press::Repeat,
            (true, false) => {
                if self.held.keys.len() >= MOST_HELD {
                    return Err("too many keys at once".into());
                }
                // Before pressing, so that a failure halfway is still released.
                self.held.keys.insert(usage);
                Press::Down
            }
            (false, true) => Press::Up,
            (false, false) => return Ok(()),
        };
        self.injector.key(usage, press)?;
        if press == Press::Up {
            self.held.keys.remove(&usage);
        }
        Ok(())
    }

    fn button(&mut self, wire::Button { number, down }: wire::Button) -> Result<(), String> {
        let button = Button::from_number(number).ok_or("unknown button")?;
        if self.held.buttons.contains(&button) == down {
            return Ok(());
        }
        if down {
            self.held.buttons.insert(button);
        }
        self.injector.button(button, down)?;
        if !down {
            self.held.buttons.remove(&button);
        }
        Ok(())
    }

    /// Let go of everything. Nothing can be pressed afterwards.
    pub fn end(&mut self) {
        self.over = true;
        // One failure must not keep the others pressed.
        for usage in std::mem::take(&mut self.held.keys).into_iter().rev() {
            let _ = self.injector.key(usage, Press::Up);
        }
        for button in std::mem::take(&mut self.held.buttons) {
            let _ = self.injector.button(button, false);
        }
    }
}

impl<I: Injector> Drop for Lease<I> {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Recorder {
        log: Arc<Mutex<Vec<String>>>,
        broken: bool,
    }
    impl Recorder {
        fn add(&self, entry: String) -> Result<(), String> {
            self.log.lock().unwrap().push(entry);
            if self.broken {
                Err("broken".into())
            } else {
                Ok(())
            }
        }
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.log.lock().unwrap())
        }
    }
    impl Injector for Recorder {
        fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
            self.add(format!("move {x} {y}"))
        }
        fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
            self.add(format!("key {usage} {press:?}"))
        }
        fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
            self.add(format!("{button:?} {down}"))
        }
        fn wheel(&mut self, x: f64, y: f64) -> Result<(), String> {
            self.add(format!("wheel {x} {y}"))
        }
    }
    fn pair() -> (Sender, Lease<Recorder>, Recorder) {
        let recorder = Recorder::default();
        (Sender::new(7), Lease::new(7, recorder.clone()), recorder)
    }
    fn key(usage: u32, down: bool) -> Event {
        Event::Key { usage, down }
    }
    const CLICK: Event = Event::Button {
        button: Button::Left,
        down: true,
    };

    #[test]
    fn a_click_lands_in_place_even_when_motion_is_lost_late_or_doubled() {
        let (mut sender, mut lease, recorder) = pair();
        sender.moved(10., 0.);
        let first = sender.motion();
        sender.moved(5., -3.);
        let lost = sender.motion();
        lease.motion(first).unwrap();
        lease.apply(sender.action(CLICK).unwrap()).unwrap();
        lease.motion(lost).unwrap();
        lease.motion(first).unwrap();
        assert_eq!(recorder.take(), ["move 10 0", "move 5 -3", "Left true"]);
        // A beat makes up for the last motion of all.
        sender.moved(1., 1.);
        lease.apply(sender.beat()).unwrap();
        assert_eq!(recorder.take(), ["move 1 1"]);
    }

    #[test]
    fn held_keys_repeat_and_are_released_however_the_lease_ends() {
        let (mut sender, mut lease, recorder) = pair();
        for event in [key(0xE1, true), key(4, true), key(4, true), CLICK] {
            lease.apply(sender.action(event).unwrap()).unwrap();
        }
        assert_eq!(
            recorder.take(),
            ["key 225 Down", "key 4 Down", "key 4 Repeat", "Left true"]
        );
        drop(lease);
        assert_eq!(recorder.take(), ["key 225 Up", "key 4 Up", "Left false"]);
        // A key held since before the lease is not released on the other computer.
        assert!(sender.action(key(9, false)).is_none());
    }

    #[test]
    fn bad_input_ends_the_lease_and_nothing_follows() {
        let good = |sender: &mut Sender| sender.action(key(5, true)).unwrap();
        type Spoil = fn(&mut Action);
        let spoils: [Spoil; 8] = [
            |a| a.lease = 6,
            |a| a.sequence = 1,
            |a| a.sequence = 9,
            |a| a.what = None,
            |a| a.at = None,
            |a| a.at.as_mut().unwrap().x = f64::NAN,
            |a| {
                a.what = Some(What::Key(wire::Key {
                    usage: 3,
                    down: true,
                }))
            },
            |a| {
                a.what = Some(What::Button(wire::Button {
                    number: 0,
                    down: true,
                }))
            },
        ];
        for spoil in spoils {
            let (mut sender, mut lease, recorder) = pair();
            lease.apply(sender.action(key(4, true)).unwrap()).unwrap();
            let mut bad = good(&mut sender);
            spoil(&mut bad);
            assert!(lease.apply(bad).is_err());
            assert_eq!(recorder.take(), ["key 4 Down", "key 4 Up"]);
            assert!(lease.apply(good(&mut sender)).is_err());
            sender.moved(1., 1.);
            lease.motion(sender.motion()).unwrap();
            assert!(recorder.take().is_empty());
        }
    }

    #[test]
    fn motion_of_an_earlier_lease_is_ignored() {
        let (_, mut lease, recorder) = pair();
        let mut old = Sender::new(6);
        old.moved(50., 50.);
        lease.motion(old.motion()).unwrap();
        assert!(recorder.take().is_empty());
    }

    #[test]
    fn a_key_that_failed_to_press_is_still_released() {
        let recorder = Recorder {
            broken: true,
            ..Recorder::default()
        };
        let (mut sender, mut lease) = (Sender::new(7), Lease::new(7, recorder.clone()));
        assert!(lease.apply(sender.action(key(4, true)).unwrap()).is_err());
        assert_eq!(recorder.take(), ["key 4 Down", "key 4 Up"]);
    }
}
