//! Where the pointer goes over to another computer, and where it comes in.
use nexus_control::Side;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// One display. The right and the bottom are just outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}
impl Screen {
    fn has(&self, (x, y): (f64, f64)) -> bool {
        (self.left..self.right).contains(&x) && self.level(y)
    }
    fn level(&self, y: f64) -> bool {
        (self.top..self.bottom).contains(&y)
    }
    fn turned(&self) -> Self {
        Self {
            left: self.top,
            top: self.left,
            right: self.bottom,
            bottom: self.right,
        }
    }
}

/// With x and y exchanged, the top is on the left and the bottom on the right.
fn turned(side: Side, screens: &[Screen]) -> Option<(Side, Vec<Screen>)> {
    let side = match side {
        Side::Left | Side::Right => return None,
        Side::Above => Side::Left,
        Side::Below => Side::Right,
    };
    Some((side, screens.iter().map(Screen::turned).collect()))
}

/// Corners are left alone. Both systems and many people use them for something else.
const CORNER: f64 = 12.;
/// How far inside the edge the pointer comes in, so that it does not go straight back.
const INSIDE: f64 = 8.;
/// How long the pointer rests against the edge before it goes over.
const REST: Duration = Duration::from_millis(150);
/// The same at the top and bottom, where menus, the Dock and the taskbar are.
const LONG_REST: Duration = Duration::from_millis(400);
const LOOK: Duration = Duration::from_millis(15);

/// How high the pointer is, from 0 to 1, if it touches an edge with no display behind it. Above
/// and below it is how far from the left.
pub(crate) fn touching(side: Side, at: (f64, f64), screens: &[Screen]) -> Option<f64> {
    if let Some((side, screens)) = turned(side, screens) {
        return touching(side, (at.1, at.0), &screens);
    }
    let here = screens.iter().find(|screen| screen.has(at))?;
    let (x, y) = at;
    let beyond = |other: &Screen| match side {
        Side::Left => other.left < here.left,
        _ => other.right > here.right,
    };
    let touches = match side {
        Side::Left => x < here.left + 1.,
        _ => x >= here.right - 1.,
    };
    let corner = y < here.top + CORNER || y >= here.bottom - CORNER;
    let outermost = !screens.iter().any(|other| beyond(other) && other.level(y));
    (touches && !corner && outermost).then(|| (y - here.top) / (here.bottom - here.top))
}

/// The place where the pointer comes in: on the outermost display of that side.
pub(crate) fn way_in(side: Side, height: f64, screens: &[Screen]) -> Option<(f64, f64)> {
    if let Some((side, screens)) = turned(side, screens) {
        return way_in(side, height, &screens).map(|(y, x)| (x, y));
    }
    let far = |screen: &&Screen| match side {
        Side::Left => -screen.left,
        _ => screen.right,
    };
    let screen = screens.iter().max_by(|a, b| far(a).total_cmp(&far(b)))?;
    let x = match side {
        Side::Left => screen.left + INSIDE,
        _ => screen.right - 1. - INSIDE,
    };
    let y = screen.top + height * (screen.bottom - screen.top);
    // The height of a corner on one computer may be none on the other, so keep out of them.
    let y = y.clamp(screen.top + CORNER, screen.bottom - 1. - CORNER);
    Some((x, y))
}

/// Decides when a pointer at the edge means to go over.
struct Rest {
    /// How long it takes.
    lasting: Duration,
    /// The pointer was away from the edge since watching began.
    armed: bool,
    since: Option<Instant>,
}
impl Rest {
    fn new(side: Side) -> Self {
        Self {
            lasting: if side.is_busy() { LONG_REST } else { REST },
            armed: false,
            since: None,
        }
    }
    fn look(&mut self, height: Option<f64>, dragging: bool, now: Instant) -> Option<f64> {
        let Some(height) = height else {
            self.armed = true;
            self.since = None;
            return None;
        };
        if dragging {
            // Letting go at the edge is the end of the drag, not a wish to go over.
            self.armed = false;
        }
        if !self.armed {
            return None;
        }
        let since = *self.since.get_or_insert(now);
        (now - since >= self.lasting).then_some(height)
    }
}

/// Watches the pointer of this computer until it goes over the edge, or until dropped. Only
/// looks at where the pointer is, and holds nothing back.
pub struct EdgeWatch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl EdgeWatch {
    pub fn start(side: Side, reached: impl FnOnce(f64) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut rest = Rest::new(side);
            while !flag.load(Ordering::SeqCst) {
                std::thread::sleep(LOOK);
                let (at, dragging) = crate::pointer_now();
                let height = at.and_then(|at| touching(side, at, &crate::screens()));
                let Some(height) = rest.look(height, dragging, Instant::now()) else {
                    continue;
                };
                if crate::screen_locked() {
                    rest = Rest::new(side);
                    continue;
                }
                return reached(height);
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for EdgeWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

/// Put the pointer of this computer just inside the edge on that side.
pub fn come_back(side: Side, height: f64) {
    if let Some((x, y)) = way_in(side, height, &crate::screens()) {
        crate::place_pointer(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: f64, top: f64, right: f64, bottom: f64) -> Screen {
        Screen {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn only_outer_edges_lead_over() {
        // A smaller display to the left of the main one, higher up.
        let all = [screen(0., 0., 1000., 800.), screen(-500., -200., 0., 200.)];
        let right = |x, y| touching(Side::Right, (x, y), &all);
        let left = |x, y| touching(Side::Left, (x, y), &all);
        assert_eq!(right(999., 400.), Some(0.5));
        assert_eq!(right(999.9, 400.), Some(0.5));
        assert_eq!(right(998., 400.), None);
        // Between the displays the pointer goes on to the next one.
        assert_eq!(right(-1., 100.), None);
        assert_eq!(left(0., 100.), None);
        assert_eq!(left(-500., 0.), Some(0.5));
        // Below the smaller display there is nothing further left.
        assert_eq!(left(0., 600.), Some(0.75));
        for corner in [0., 11., 788., 799.] {
            assert_eq!(right(999., corner), None);
        }
        assert_eq!(touching(Side::Left, (5., 5.), &[]), None);
    }

    #[test]
    fn coming_in_never_touches_the_edge() {
        let all = [screen(0., 0., 1000., 800.), screen(-500., -200., 0., 200.)];
        assert_eq!(way_in(Side::Right, 0.5, &all), Some((991., 400.)));
        assert_eq!(way_in(Side::Left, 0.5, &all), Some((-492., 0.)));
        for side in [Side::Left, Side::Right, Side::Above, Side::Below] {
            for height in [0., 0.3, 1.] {
                let at = way_in(side, height, &all).unwrap();
                assert!(all.iter().any(|screen| screen.has(at)));
                assert_eq!(touching(side, at, &all), None);
            }
        }
        assert_eq!(way_in(Side::Left, 0.5, &[]), None);
    }

    #[test]
    fn going_over_takes_a_moment_at_the_edge_and_no_drag() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut rest = Rest::new(Side::Left);
        // Already there when watching began.
        assert_eq!(rest.look(Some(0.5), false, at(0)), None);
        assert_eq!(rest.look(Some(0.5), false, at(900)), None);
        rest.look(None, false, at(1000));
        assert_eq!(rest.look(Some(0.5), false, at(1010)), None);
        assert_eq!(rest.look(Some(0.5), false, at(1100)), None);
        // Touching it briefly does nothing.
        rest.look(None, false, at(1110));
        assert_eq!(rest.look(Some(0.4), false, at(1200)), None);
        assert_eq!(rest.look(Some(0.6), false, at(1350)), Some(0.6));
        // A window dragged to the edge stays, also after it was let go.
        rest.look(None, true, at(2000));
        assert_eq!(rest.look(Some(0.5), true, at(2010)), None);
        assert_eq!(rest.look(Some(0.5), false, at(2900)), None);

        let mut rest = Rest::new(Side::Above);
        rest.look(None, false, at(0));
        assert_eq!(rest.look(Some(0.5), false, at(10)), None);
        assert_eq!(rest.look(Some(0.5), false, at(400)), None);
        assert_eq!(rest.look(Some(0.5), false, at(410)), Some(0.5));
    }

    #[test]
    fn the_top_and_bottom_lead_over_too() {
        // A smaller display above the main one, further left.
        let all = [screen(0., 0., 1000., 800.), screen(-200., -500., 200., 0.)];
        let above = |x, y| touching(Side::Above, (x, y), &all);
        let below = |x, y| touching(Side::Below, (x, y), &all);
        assert_eq!(below(250., 799.), Some(0.25));
        assert_eq!(below(250., 799.9), Some(0.25));
        assert_eq!(below(250., 798.), None);
        assert_eq!(above(750., 0.), Some(0.75));
        // Between the displays the pointer goes on to the next one.
        assert_eq!(above(100., 0.), None);
        assert_eq!(below(100., -1.), None);
        assert_eq!(above(0., -500.), Some(0.5));
        for corner in [0., 11., 988., 999.] {
            assert_eq!(below(corner, 799.), None);
        }
        assert_eq!(way_in(Side::Above, 0.5, &all), Some((0., -492.)));
        assert_eq!(way_in(Side::Below, 0.25, &all), Some((250., 791.)));
    }
}
