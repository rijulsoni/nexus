//! One more display for this Mac that exists only as a picture for another computer. macOS has no
//! documented way for this. The classes used here are in CoreGraphics without being announced, so
//! all of them are looked up by name, and without them there is just no extra display.
use crate::{
    mac_input::{active_displays, bounds},
    video::Room,
};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    encode::{Encode, Encoding},
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
    sel,
};
use objc2_foundation::{ns_string, NSArray};
use std::{
    ffi::CStr,
    sync::atomic::{AtomicU32, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};

const DISPLAY: &CStr = c"CGVirtualDisplay";
const DESCRIPTOR: &CStr = c"CGVirtualDisplayDescriptor";
const SETTINGS: &CStr = c"CGVirtualDisplaySettings";
const MODE: &CStr = c"CGVirtualDisplayMode";
/// How long macOS may take to turn it on.
const PATIENCE: Duration = Duration::from_secs(3);
/// From this width on, everything is drawn with twice the pixels, or it would be tiny.
const DENSE_FROM: u32 = 2560;

/// What macOS calls the extra display, or 0 without one.
static NOW: AtomicU32 = AtomicU32::new(0);
pub(crate) fn number() -> Option<u32> {
    Some(NOW.load(Ordering::SeqCst)).filter(|number| *number != 0)
}

#[repr(C)]
struct Size(f64, f64);
// SAFETY: the same layout as CGSize.
unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

/// Exists until dropped, and then its windows move to another display.
pub(crate) struct Extra {
    _display: Retained<AnyObject>,
    _queue: DispatchRetained<DispatchQueue>,
}
impl Drop for Extra {
    fn drop(&mut self) {
        NOW.store(0, Ordering::SeqCst);
    }
}

/// Whether this macOS has everything that is needed. Creates nothing.
pub fn can_add_display() -> bool {
    let has = |class: &CStr, methods: &[objc2::runtime::Sel]| {
        AnyClass::get(class).is_some_and(|class| {
            methods
                .iter()
                .all(|method| class.instance_method(*method).is_some())
        })
    };
    has(
        DISPLAY,
        &[
            sel!(initWithDescriptor:),
            sel!(applySettings:),
            sel!(displayID),
        ],
    ) && has(
        DESCRIPTOR,
        &[
            sel!(setName:),
            sel!(setMaxPixelsWide:),
            sel!(setMaxPixelsHigh:),
            sel!(setSizeInMillimeters:),
            sel!(setVendorID:),
            sel!(setProductID:),
            sel!(setSerialNum:),
            sel!(setQueue:),
        ],
    ) && has(SETTINGS, &[sel!(setHiDPI:), sel!(setModes:)])
        && has(MODE, &[sel!(initWithWidth:height:refreshRate:)])
}

/// The pixels of a display that fills `room`, and whether two of them make a point.
fn shape((width, height, _): Room) -> (u32, u32, bool) {
    let even = |side: u16, least, most| (u32::from(side) / 4 * 4).clamp(least, most);
    let (width, height) = (even(width, 800, 3840), even(height, 600, 2400));
    (width, height, width >= DENSE_FROM)
}

impl Extra {
    pub fn new(room: Room) -> Result<Self, String> {
        if !can_add_display() {
            return Err("this macOS cannot add a display".into());
        }
        let (wide, high, dense) = shape(room);
        let class = |name| AnyClass::get(name).ok_or("this macOS cannot add a display");
        let queue = DispatchQueue::new("nexus.extra-display", None);
        let object: &AnyObject = queue.as_ref();
        let (points_wide, points_high) = if dense {
            (wide / 2, high / 2)
        } else {
            (wide, high)
        };
        // About 110 points an inch, like an ordinary display.
        let size = Size(f64::from(points_wide) * 0.23, f64::from(points_high) * 0.23);
        // SAFETY: `can_add_display` found all of these methods, and the types are those that
        // the classes give for them.
        let display = unsafe {
            let descriptor: Retained<AnyObject> = msg_send![class(DESCRIPTOR)?, new];
            let () = msg_send![&descriptor, setQueue: object];
            let () = msg_send![&descriptor, setName: ns_string!("NEXUS")];
            let () = msg_send![&descriptor, setMaxPixelsWide: wide];
            let () = msg_send![&descriptor, setMaxPixelsHigh: high];
            let () = msg_send![&descriptor, setSizeInMillimeters: size];
            let () = msg_send![&descriptor, setVendorID: 0x4e58u32];
            let () = msg_send![&descriptor, setProductID: 1u32];
            // macOS remembers the size and the place of each display, and must not give one the
            // size of another.
            let () = msg_send![&descriptor, setSerialNum: (wide << 16) | high];
            let new: Allocated<AnyObject> = msg_send![class(DISPLAY)?, alloc];
            let display: Option<Retained<AnyObject>> =
                msg_send![new, initWithDescriptor: &*descriptor];
            let display = display.ok_or("macOS did not add a display")?;

            let new: Allocated<AnyObject> = msg_send![class(MODE)?, alloc];
            let mode: Option<Retained<AnyObject>> =
                msg_send![new, initWithWidth: points_wide, height: points_high, refreshRate: 60f64];
            let modes = NSArray::from_retained_slice(&[mode.ok_or("macOS refused the size")?]);
            let settings: Retained<AnyObject> = msg_send![class(SETTINGS)?, new];
            let () = msg_send![&settings, setHiDPI: u32::from(dense)];
            let () = msg_send![&settings, setModes: &*modes];
            let taken: bool = msg_send![&display, applySettings: &*settings];
            if !taken {
                return Err("macOS did not turn the extra display on".into());
            }
            display
        };
        // SAFETY: as above.
        let number: u32 = unsafe { msg_send![&display, displayID] };
        let extra = Self {
            _display: display,
            _queue: queue,
        };
        let until = Instant::now() + PATIENCE;
        let ready = || {
            let area = bounds(number);
            let size = (area.width as u32, area.height as u32);
            active_displays().contains(&number) && size == (points_wide, points_high)
        };
        while !ready() {
            if Instant::now() > until {
                return Err("macOS did not turn the extra display on".into());
            }
            sleep(Duration::from_millis(50));
        }
        NOW.store(number, Ordering::SeqCst);
        Ok(extra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_fits_the_viewer_within_reason() {
        for (room, wanted) in [
            ((1920, 1080, 0), (1920, 1080, false)),
            ((1063, 701, 0), (1060, 700, false)),
            ((2880, 1800, 0), (2880, 1800, true)),
            ((0, 0, 0), (800, 600, false)),
            ((u16::MAX, u16::MAX, 0), (3840, 2400, true)),
        ] {
            assert_eq!(shape(room), wanted);
        }
    }

    /// Changes the displays of this Mac for a moment, so it only runs when asked for by name.
    #[test]
    #[ignore = "adds a display for a moment"]
    fn a_real_display_comes_and_goes() {
        let before = active_displays();
        for (room, width) in [((1280, 800, 0), 1280.), ((2880, 1800, 0), 1440.)] {
            let extra = Extra::new(room).unwrap();
            let number = number().unwrap();
            let bounds = bounds(number);
            println!(
                "PROBE {room:?} before {before:?} now {:?} at {bounds:?}",
                active_displays()
            );
            assert!(!before.contains(&number) && bounds.width == width);
            drop(extra);
            let until = Instant::now() + PATIENCE;
            while active_displays().contains(&number) && Instant::now() < until {
                sleep(Duration::from_millis(50));
            }
            println!("PROBE after {:?}", active_displays());
            assert_eq!(active_displays(), before);
        }
    }
}
