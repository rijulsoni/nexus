//! Carries out shared keyboard and mouse input on macOS.
use crate::edge::{touching, way_in, Screen};
use crate::keys::{extra, mac_code, modifier};
use crate::{mac_extra, video::EXTRA};
use nexus_control::{Button, Injector, Press, Side};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    time::{Duration, Instant},
};

type Event = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    origin: Point,
    pub width: f64,
    pub height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreate(source: *const c_void) -> Event;
    fn CGEventCreateKeyboardEvent(source: *const c_void, code: u16, down: bool) -> Event;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: Point, button: u32) -> Event;
    fn CGEventCreateScrollWheelEvent2(
        source: *const c_void,
        unit: u32,
        count: u32,
        y: i32,
        x: i32,
        z: i32,
    ) -> Event;
    fn CGEventKeyboardSetUnicodeString(event: Event, count: usize, text: *const u16);
    fn CGEventSetType(event: Event, kind: u32);
    fn CGEventSetFlags(event: Event, flags: u64);
    fn CGEventSetIntegerValueField(event: Event, field: u32, value: i64);
    fn CGEventGetLocation(event: Event) -> Point;
    fn CGEventPost(tap: u32, event: Event);
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> Rect;
    fn CGEventSourceButtonState(source: i32, button: u32) -> bool;
    fn CGWarpMouseCursorPosition(at: Point) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: *const c_void);
}

const FLAGS_CHANGED: u32 = 12;
const CLICKS: u32 = 1;
const DELTA_X: u32 = 4;
const DELTA_Y: u32 = 5;
const REPEATED: u32 = 8;
const USER_DATA: u32 = 42;
/// Marks the events made here, so that capture on this Mac leaves them alone.
pub(crate) const OURS: i64 = 0x4E45_5855;
/// How long the system may still report where the pointer was before our last movement.
const SETTLE: Duration = Duration::from_millis(60);
/// Two clicks this close in time and place make a double click.
const DOUBLE: Duration = Duration::from_millis(500);
const NEAR: f64 = 4.;

/// An event that is released when it goes out of scope.
pub(crate) struct Made(pub(crate) Event);
impl Made {
    fn new(event: Event) -> Result<Self, String> {
        if event.is_null() {
            return Err("macOS could not create an input event".into());
        }
        Ok(Self(event))
    }
    /// macOS keeps the first mark an event gets, so nothing can take it off again.
    pub(crate) fn mark(&self) {
        // SAFETY: the event is valid.
        unsafe { CGEventSetIntegerValueField(self.0, USER_DATA, OURS) };
    }
}
impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: created by a function that hands over ownership, and not null.
        unsafe { CFRelease(self.0) }
    }
}

struct Click {
    button: Button,
    at: Point,
    time: Instant,
    count: i64,
}

/// Controls this Mac. macOS drops the events unless the user has allowed it, so check
/// `preflight` first.
pub struct MacInjector {
    held: BTreeSet<u32>,
    buttons: BTreeSet<Button>,
    sent: Option<(Point, Instant)>,
    click: Option<Click>,
    /// Parts of a pixel left over from scrolling.
    rest: Point,
    post: fn(&Made),
}

impl Default for MacInjector {
    fn default() -> Self {
        Self {
            held: BTreeSet::new(),
            buttons: BTreeSet::new(),
            sent: None,
            click: None,
            rest: Point { x: 0., y: 0. },
            // SAFETY: the event is valid while it is borrowed. 0 is the hardware tap.
            post: |event| unsafe { CGEventPost(0, event.0) },
        }
    }
}

impl MacInjector {
    /// Builds events without ever posting one, and leaves the real pointer out of it.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self {
            post: |_| panic!("a test must not post"),
            sent: Some((Point { x: 100., y: 100. }, Instant::now() + SETTLE * 100)),
            ..Self::default()
        }
    }

    fn send(&self, event: &Made) {
        event.mark();
        (self.post)(event);
    }

    fn flags(&self) -> u64 {
        self.held
            .iter()
            .filter_map(|usage| modifier(*usage))
            .fold(0, |all, one| all | one)
    }

    fn pointer(&self) -> Result<Point, String> {
        if let Some((at, time)) = self.sent {
            if time.elapsed() < SETTLE {
                return Ok(at);
            }
        }
        location()
    }

    fn mouse(&self, kind: u32, at: Point, number: u32) -> Result<Made, String> {
        // SAFETY: plain values; the result is checked.
        let event = unsafe { CGEventCreateMouseEvent(std::ptr::null(), kind, at, number) };
        let event = Made::new(event)?;
        // SAFETY: the event is valid.
        unsafe { CGEventSetFlags(event.0, self.flags()) };
        Ok(event)
    }

    pub(crate) fn make_motion(&mut self, x: f64, y: f64) -> Result<Made, String> {
        let from = self.pointer()?;
        let wanted = Point {
            x: from.x + x,
            y: from.y + y,
        };
        let event = self.make_place(nearest(wanted, &displays()))?;
        // SAFETY: the event is valid. Games and 3D programs read these instead of the place.
        unsafe {
            CGEventSetIntegerValueField(event.0, DELTA_X, x.round() as i64);
            CGEventSetIntegerValueField(event.0, DELTA_Y, y.round() as i64);
        }
        Ok(event)
    }

    fn make_place(&mut self, at: Point) -> Result<Made, String> {
        // Programs only follow a drag when it is announced as one.
        let (kind, number) = match self.buttons.first() {
            None => (5, 0),
            Some(Button::Left) => (6, 0),
            Some(Button::Right) => (7, 1),
            Some(Button::Middle) => (27, 2),
        };
        let event = self.mouse(kind, at, number)?;
        self.sent = Some((at, Instant::now()));
        Ok(event)
    }

    pub(crate) fn make_button(&mut self, button: Button, down: bool) -> Result<Made, String> {
        let at = self.pointer()?;
        if down {
            self.buttons.insert(button);
            let again = self.click.take().filter(|last| {
                last.button == button
                    && last.time.elapsed() < DOUBLE
                    && (last.at.x - at.x).hypot(last.at.y - at.y) < NEAR
            });
            self.click = Some(Click {
                button,
                at,
                time: Instant::now(),
                count: again.map_or(1, |last| last.count + 1),
            });
        } else {
            self.buttons.remove(&button);
        }
        let (press, release, number) = match button {
            Button::Left => (1, 2, 0),
            Button::Right => (3, 4, 1),
            Button::Middle => (25, 26, 2),
        };
        let event = self.mouse(if down { press } else { release }, at, number)?;
        let clicks = self.click.as_ref().filter(|last| last.button == button);
        let clicks = clicks.map_or(1, |last| last.count);
        // SAFETY: the event is valid.
        unsafe { CGEventSetIntegerValueField(event.0, CLICKS, clicks) };
        Ok(event)
    }

    /// Absent for keys that a Mac does not have.
    pub(crate) fn make_key(&mut self, usage: u32, press: Press) -> Result<Option<Made>, String> {
        let Some(code) = mac_code(usage) else {
            return Ok(None);
        };
        let down = press != Press::Up;
        if down {
            self.held.insert(usage);
        } else {
            self.held.remove(&usage);
        }
        let is_modifier = modifier(usage).is_some();
        if is_modifier && press == Press::Repeat {
            return Ok(None);
        }
        // SAFETY: plain values; the result is checked before it is used.
        let event = Made::new(unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), code, down) })?;
        unsafe {
            if is_modifier {
                CGEventSetType(event.0, FLAGS_CHANGED);
            }
            CGEventSetFlags(event.0, self.flags() | extra(usage));
            CGEventSetIntegerValueField(event.0, REPEATED, (press == Press::Repeat).into());
        }
        Ok(Some(event))
    }

    /// The key itself is A, but programs read the text that comes with it. Without modifiers, or
    /// it would be a shortcut.
    fn make_letter(letter: char, down: bool) -> Result<Made, String> {
        let mut units = [0; 2];
        let units = letter.encode_utf16(&mut units);
        // SAFETY: plain values; the result is checked before it is used.
        let event = Made::new(unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), 0, down) })?;
        // SAFETY: the event is valid, and so are that many units, which are copied.
        unsafe {
            CGEventSetFlags(event.0, 0);
            CGEventKeyboardSetUnicodeString(event.0, units.len(), units.as_ptr());
        }
        Ok(event)
    }

    pub(crate) fn make_wheel(&mut self, x: f64, y: f64) -> Result<Option<Made>, String> {
        let (x, y) = (self.rest.x + x, self.rest.y + y);
        self.rest = Point {
            x: x.fract(),
            y: y.fract(),
        };
        let (x, y) = (x.trunc() as i32, y.trunc() as i32);
        if (x, y) == (0, 0) {
            return Ok(None);
        }
        // SAFETY: plain values; unit 0 is pixels. The result is checked.
        let event = unsafe { CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 2, y, x, 0) };
        let event = Made::new(event)?;
        // SAFETY: the event is valid.
        unsafe { CGEventSetFlags(event.0, self.flags()) };
        Ok(Some(event))
    }
}

impl Injector for MacInjector {
    fn motion(&mut self, x: f64, y: f64) -> Result<(), String> {
        let event = self.make_motion(x, y)?;
        self.send(&event);
        Ok(())
    }
    fn key(&mut self, usage: u32, press: Press) -> Result<(), String> {
        if let Some(event) = self.make_key(usage, press)? {
            self.send(&event);
        }
        Ok(())
    }
    fn letter(&mut self, letter: char) -> Result<(), String> {
        for down in [true, false] {
            self.send(&Self::make_letter(letter, down)?);
        }
        Ok(())
    }
    fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
        let event = self.make_button(button, down)?;
        self.send(&event);
        Ok(())
    }
    fn wheel(&mut self, x: f64, y: f64) -> Result<(), String> {
        if let Some(event) = self.make_wheel(x, y)? {
            self.send(&event);
        }
        Ok(())
    }
    fn edge(&mut self, side: Side) -> Option<f64> {
        let at = self.pointer().ok()?;
        touching(side, (at.x, at.y), &screens())
    }
    fn enter(&mut self, side: Side, height: f64) -> Result<(), String> {
        let (x, y) = way_in(side, height, &screens()).ok_or("no display is on")?;
        let event = self.make_place(Point { x, y })?;
        self.send(&event);
        Ok(())
    }
    fn point(&mut self, display: u8, x: f64, y: f64) -> Result<(), String> {
        let area = bounds(numbered(display).ok_or("no display is on")?);
        let wanted = Point {
            x: area.origin.x + x * area.width,
            y: area.origin.y + y * area.height,
        };
        let event = self.make_place(nearest(wanted, &[area]))?;
        self.send(&event);
        Ok(())
    }
}

/// Goes to a place on the display with this number, from 0 to 1, while the left button is held or
/// not. Returns where that is.
pub fn point_on(number: u8, x: f64, y: f64, held: bool) -> Result<(f64, f64), String> {
    let mut mac = MacInjector::default();
    if held {
        mac.buttons.insert(Button::Left);
    }
    mac.point(number, x, y)?;
    mac.sent
        .map(|(at, _)| (at.x, at.y))
        .ok_or_else(|| "the pointer did not move".into())
}

fn location() -> Result<Point, String> {
    // SAFETY: a null source is allowed, and the result is checked and released.
    let now = Made::new(unsafe { CGEventCreate(std::ptr::null()) })?;
    Ok(unsafe { CGEventGetLocation(now.0) })
}

/// Where the pointer is, and whether a mouse button is down.
pub(crate) fn pointer_now() -> (Option<(f64, f64)>, bool) {
    // SAFETY: plain values. 0 is the state of this login session.
    let down = (0..3).any(|button| unsafe { CGEventSourceButtonState(0, button) });
    (location().ok().map(|at| (at.x, at.y)), down)
}

/// Where the pointer is on the display that a viewer means with this number, both from 0 to 1.
pub fn pointer_on(number: u8) -> Option<(f64, f64)> {
    let area = bounds(numbered(number)?);
    let at = location().ok()?;
    share_of(at, area)
}
fn share_of(at: Point, area: Rect) -> Option<(f64, f64)> {
    let (x, y) = (
        (at.x - area.origin.x) / area.width,
        (at.y - area.origin.y) / area.height,
    );
    ((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)).then_some((x, y))
}

pub(crate) fn place_pointer(x: f64, y: f64) {
    // SAFETY: plain values. macOS ignores the mouse for a moment after the first call, unless
    // the second one follows.
    unsafe {
        CGWarpMouseCursorPosition(Point { x, y });
        CGAssociateMouseAndMouseCursorPosition(1);
    }
}

pub(crate) fn screens() -> Vec<Screen> {
    let screen = |area: Rect| Screen {
        left: area.origin.x,
        top: area.origin.y,
        right: area.origin.x + area.width,
        bottom: area.origin.y + area.height,
    };
    displays().into_iter().map(screen).collect()
}

fn displays() -> Vec<Rect> {
    active_displays().into_iter().map(bounds).collect()
}
pub(crate) fn bounds(display: u32) -> Rect {
    // SAFETY: takes any display number and returns a plain value.
    unsafe { CGDisplayBounds(display) }
}

/// The display that a viewer means with this number, or the main one if there is none like that.
pub(crate) fn numbered(number: u8) -> Option<u32> {
    let extra = mac_extra::number();
    if number == EXTRA && extra.is_some() {
        return extra;
    }
    let mut all = active_displays();
    all.retain(|display| Some(*display) != extra);
    all.get(usize::from(number)).or(all.first()).copied()
}

/// What macOS calls the displays that are on, the main one first.
pub(crate) fn active_displays() -> Vec<u32> {
    let mut list = [0u32; 16];
    let mut count = 0;
    // SAFETY: the list holds 16 entries and `count` is a valid place to write.
    if unsafe { CGGetActiveDisplayList(16, list.as_mut_ptr(), &mut count) } != 0 {
        return Vec::new();
    }
    list[..count.min(16) as usize].to_vec()
}

/// The closest place that is on a display. Displays can leave gaps between them.
fn nearest(wanted: Point, displays: &[Rect]) -> Point {
    let inside = |area: &Rect| Point {
        x: wanted
            .x
            .clamp(area.origin.x, area.origin.x + (area.width - 1.).max(0.)),
        y: wanted
            .y
            .clamp(area.origin.y, area.origin.y + (area.height - 1.).max(0.)),
    };
    let away = |at: &Point| (at.x - wanted.x).hypot(at.y - wanted.y);
    displays
        .iter()
        .map(inside)
        .min_by(|a, b| away(a).total_cmp(&away(b)))
        .unwrap_or(wanted)
}

#[cfg(test)]
mod tests {
    //! These build real macOS events and read them back. Nothing is ever posted.
    use super::*;

    extern "C" {
        fn CGEventGetType(event: Event) -> u32;
        fn CGEventGetFlags(event: Event) -> u64;
        fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
        fn CGEventKeyboardGetUnicodeString(
            event: Event,
            most: usize,
            count: *mut usize,
            text: *mut u16,
        );
    }
    const CODE: u32 = 9;
    const PIXELS_Y: u32 = 96;
    const PIXELS_X: u32 = 97;

    fn kind(event: &Made) -> u32 {
        unsafe { CGEventGetType(event.0) }
    }
    fn field(event: &Made, field: u32) -> i64 {
        unsafe { CGEventGetIntegerValueField(event.0, field) }
    }
    fn flags(event: &Made) -> u64 {
        unsafe { CGEventGetFlags(event.0) }
    }

    #[test]
    fn shortcuts_carry_their_modifiers() {
        let mut mac = MacInjector::for_tests();
        let command = mac.make_key(0xE3, Press::Down).unwrap().unwrap();
        assert_eq!((kind(&command), field(&command, CODE)), (12, 55));
        assert_eq!(flags(&command) & 0x10_0008, 0x10_0008);
        let c = mac.make_key(0x06, Press::Down).unwrap().unwrap();
        assert_eq!((kind(&c), field(&c, CODE), field(&c, REPEATED)), (10, 8, 0));
        assert_ne!(flags(&c) & 0x10_0000, 0);
        let again = mac.make_key(0x06, Press::Repeat).unwrap().unwrap();
        assert_eq!((kind(&again), field(&again, REPEATED)), (10, 1));
        assert_eq!(kind(&mac.make_key(0x06, Press::Up).unwrap().unwrap()), 11);
        let command = mac.make_key(0xE3, Press::Up).unwrap().unwrap();
        assert_eq!((kind(&command), flags(&command) & 0x10_0000), (12, 0));
        // Letting go of one Shift keeps the other.
        mac.make_key(0xE1, Press::Down).unwrap();
        mac.make_key(0xE5, Press::Down).unwrap();
        let left = mac.make_key(0xE1, Press::Up).unwrap().unwrap();
        assert_eq!(flags(&left) & 0x2_0006, 0x2_0004);
        assert!(mac.make_key(0x66, Press::Down).unwrap().is_none());
    }

    #[test]
    fn letters_carry_their_text_and_no_modifiers() {
        for letter in ['a', 'é', 'न', '👋'] {
            let event = MacInjector::make_letter(letter, true).unwrap();
            let (mut units, mut count) = ([0; 4], 0);
            // SAFETY: the event is valid, and so are four places for units.
            unsafe {
                CGEventKeyboardGetUnicodeString(event.0, 4, &mut count, units.as_mut_ptr());
            }
            assert_eq!(
                String::from_utf16_lossy(&units[..count]),
                letter.to_string()
            );
            assert_eq!((kind(&event), flags(&event) & 0x1F_0000), (10, 0));
        }
    }

    #[test]
    fn arrows_look_like_those_of_a_real_keyboard() {
        let arrow = MacInjector::for_tests()
            .make_key(0x4F, Press::Down)
            .unwrap()
            .unwrap();
        assert_eq!(flags(&arrow) & 0xA0_0000, 0xA0_0000);
    }

    #[test]
    fn clicks_count_and_drags_are_drags() {
        let mut mac = MacInjector::for_tests();
        for count in 1..=2 {
            for (down, wanted) in [(true, 1), (false, 2)] {
                let event = mac.make_button(Button::Left, down).unwrap();
                assert_eq!((kind(&event), field(&event, CLICKS)), (wanted, count));
            }
        }
        let other = mac.make_button(Button::Right, true).unwrap();
        assert_eq!((kind(&other), field(&other, CLICKS)), (3, 1));
        let drag = mac.make_motion(7., -3.).unwrap();
        assert_eq!(
            (kind(&drag), field(&drag, DELTA_X), field(&drag, DELTA_Y)),
            (7, 7, -3)
        );
        mac.make_button(Button::Right, false).unwrap();
        assert_eq!(kind(&mac.make_motion(1., 1.).unwrap()), 5);
        mac.click.as_mut().unwrap().time -= DOUBLE;
        let late = mac.make_button(Button::Right, true).unwrap();
        assert_eq!(field(&late, CLICKS), 1);
    }

    #[test]
    fn everything_sent_is_marked_as_ours() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SENT: AtomicU32 = AtomicU32::new(0);
        let mut mac = MacInjector {
            post: |event| {
                assert_eq!(field(event, USER_DATA), OURS);
                SENT.fetch_add(1, Ordering::SeqCst);
            },
            ..MacInjector::for_tests()
        };
        mac.motion(1., 1.).unwrap();
        mac.key(0x04, Press::Down).unwrap();
        mac.button(Button::Left, true).unwrap();
        mac.wheel(1., 1.).unwrap();
        assert_eq!(SENT.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn the_pointer_comes_in_on_a_real_display() {
        let mut mac = MacInjector::for_tests();
        for side in [Side::Left, Side::Right, Side::Above, Side::Below] {
            // Without a display, as on a build server, there is no way in.
            let Some((x, y)) = way_in(side, 0.5, &screens()) else {
                return;
            };
            let event = mac.make_place(Point { x, y }).unwrap();
            assert_eq!(kind(&event), 5);
            assert_eq!(mac.pointer().unwrap(), Point { x, y });
            assert_eq!(mac.edge(side), None);
        }
    }

    #[test]
    fn the_pointer_is_told_only_for_its_display() {
        let area = Rect {
            origin: Point { x: 100., y: -50. },
            width: 200.,
            height: 100.,
        };
        let told = |x, y| share_of(Point { x, y }, area);
        assert_eq!(told(150., 0.), Some((0.25, 0.5)));
        assert_eq!(told(99., 0.), None);
        assert_eq!(told(150., 51.), None);
    }

    #[test]
    fn slow_scrolling_adds_up() {
        let mut mac = MacInjector::for_tests();
        assert!(mac.make_wheel(0.5, 0.5).unwrap().is_none());
        let wheel = mac.make_wheel(0.5, 2.75).unwrap().unwrap();
        assert_eq!((field(&wheel, PIXELS_X), field(&wheel, PIXELS_Y)), (1, 3));
    }

    #[test]
    fn the_pointer_stays_on_a_display() {
        let area = |x, y, width, height| Rect {
            origin: Point { x, y },
            width,
            height,
        };
        // A smaller display to the left, higher up, with a gap below it.
        let all = [area(0., 0., 1000., 800.), area(-500., -200., 500., 400.)];
        for (from, to) in [
            ((500., 400.), (500., 400.)),
            ((-10., -50.), (-10., -50.)),
            ((2000., 900.), (999., 799.)),
            ((-20., 700.), (0., 700.)),
            ((-400., 260.), (-400., 199.)),
        ] {
            let at = nearest(
                Point {
                    x: from.0,
                    y: from.1,
                },
                &all,
            );
            assert_eq!((at.x, at.y), to, "{from:?}");
        }
        let anywhere = Point { x: 5., y: 5. };
        assert_eq!(nearest(anywhere, &[]), anywhere);
    }
}
