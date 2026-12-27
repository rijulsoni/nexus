//! What differs between operating systems: permission checks, the screen lock and input.
//! Checking a permission does not imply a working adapter.
use std::fmt;

#[cfg(any(target_os = "macos", windows))]
mod awake;
#[cfg(any(target_os = "macos", windows))]
mod battery;
#[cfg(any(target_os = "macos", windows))]
mod cards;
#[cfg(any(target_os = "macos", windows))]
pub mod clip;
#[cfg(any(target_os = "macos", windows))]
mod edge;
#[cfg(any(target_os = "macos", windows))]
mod health;
#[cfg(any(target_os = "macos", windows))]
pub mod hotkey;
pub mod keys;
#[cfg(any(target_os = "macos", windows))]
pub mod link;
#[cfg(target_os = "macos")]
mod mac_camera;
#[cfg(target_os = "macos")]
mod mac_capture;
#[cfg(target_os = "macos")]
mod mac_extra;
#[cfg(target_os = "macos")]
mod mac_input;
#[cfg(target_os = "macos")]
mod mac_mic;
#[cfg(target_os = "macos")]
mod mac_page;
#[cfg(target_os = "macos")]
mod mac_privacy;
#[cfg(target_os = "macos")]
mod mac_screen;
#[cfg(any(target_os = "macos", windows))]
pub mod notify;
#[cfg(any(windows, all(test, target_os = "macos")))]
mod pc;
#[cfg(any(target_os = "macos", windows))]
pub mod power;
#[cfg(any(target_os = "macos", windows))]
pub mod programs;
#[cfg(any(target_os = "macos", windows))]
mod reader;
#[cfg(any(target_os = "macos", windows))]
mod sound;
pub mod startup;
#[cfg(any(target_os = "macos", windows))]
pub mod thumb;
#[cfg(any(target_os = "macos", windows))]
pub mod trash;
#[cfg(any(target_os = "macos", windows))]
mod video;
#[cfg(target_os = "macos")]
#[path = "mac_webcam.rs"]
pub mod webcam;
#[cfg(windows)]
pub mod webcam;
#[cfg(windows)]
mod win_camera;
#[cfg(windows)]
mod win_capture;
#[cfg(windows)]
mod win_extra;
#[cfg(windows)]
mod win_input;
#[cfg(windows)]
mod win_mic;
#[cfg(windows)]
mod win_privacy;
#[cfg(windows)]
mod win_screen;
#[cfg(windows)]
mod win_sound;
#[cfg(target_os = "macos")]
use mac_input::{place_pointer, pointer_now, screens};
#[cfg(windows)]
use win_input::{place_pointer, pointer_now, screens};
#[cfg(target_os = "macos")]
pub use {
    edge::{come_back, EdgeWatch},
    mac_camera::{ask_for_camera, ask_for_microphone, cameras, CameraShare},
    mac_capture::Capture,
    mac_extra::can_add_display,
    mac_input::{point_on, pointer_on, MacInjector as SystemInjector},
    mac_mic::{cable, mics, MicShare, Player},
    mac_page::draw_while_covered,
    mac_privacy::Privacy,
    mac_screen::{may_see_screen, ScreenShare},
};
#[cfg(windows)]
pub use {
    edge::{come_back, EdgeWatch},
    win_camera::{cameras, CameraShare},
    win_capture::Capture,
    win_extra::{can_add_display, remove_display},
    win_input::{point_on, pointer_on, WindowsInjector as SystemInjector},
    win_mic::{cable, mics, MicShare, Player},
    win_privacy::Privacy,
    win_screen::ScreenShare,
};

#[cfg(any(target_os = "macos", windows))]
pub use awake::Awake;
#[cfg(any(target_os = "macos", windows))]
pub use battery::battery;
#[cfg(any(target_os = "macos", windows))]
pub use cards::cards;
#[cfg(any(target_os = "macos", windows))]
pub use health::{health, Health};

/// How many displays are on, without one that is only for a viewer.
#[cfg(target_os = "macos")]
pub fn display_count() -> usize {
    screens().len()
}
#[cfg(windows)]
pub fn display_count() -> usize {
    win_input::display_count()
}

/// How often capture asks the system whether it should end. Asking takes time during which
/// input waits, so it must not happen for every event.
#[cfg(any(target_os = "macos", windows))]
const CHECK: std::time::Duration = std::time::Duration::from_millis(100);

/// Why capture ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Control, Option and Escape. On Windows Control, Alt and Escape.
    Shortcut,
    /// The receiver of the events is gone or cannot keep up.
    Receiver,
    /// The system stopped handing events over, so key releases may have been missed.
    Interrupted,
    Locked,
    /// A password field on this Mac hides the keyboard from programs, so typing would go
    /// there and not to the other computer.
    PasswordField,
}
impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shortcut => "control returned to this computer",
            Self::Receiver => "the other computer could not keep up",
            Self::Interrupted => "this computer interrupted sharing",
            Self::Locked => "this computer was locked",
            Self::PasswordField => "a password field on this computer is active",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Granted,
    NotGranted,
    Unchecked,
}

impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Granted => "granted",
            Self::NotGranted => "not granted",
            Self::Unchecked => "not checked",
        })
    }
}

#[derive(Debug)]
pub struct Permissions {
    pub listen: Access,
    pub post: Access,
    pub screen: Access,
}

#[cfg(not(target_os = "macos"))]
pub fn preflight() -> Permissions {
    Permissions {
        listen: Access::Unchecked,
        post: Access::Unchecked,
        screen: Access::Unchecked,
    }
}

#[cfg(target_os = "macos")]
pub fn preflight() -> Permissions {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightListenEventAccess() -> bool;
        fn CGPreflightPostEventAccess() -> bool;
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    fn access(value: bool) -> Access {
        if value {
            Access::Granted
        } else {
            Access::NotGranted
        }
    }
    // SAFETY: These macOS 10.15+ CoreGraphics queries take no arguments
    // and return C bool. They neither request permission nor install hooks.
    unsafe {
        Permissions {
            listen: access(CGPreflightListenEventAccess()),
            post: access(CGPreflightPostEventAccess()),
            screen: access(CGPreflightScreenCaptureAccess()),
        }
    }
}

/// Whether the screen is locked. Systems without a check here report `false`.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn screen_locked() -> bool {
    false
}

#[cfg(windows)]
pub fn screen_locked() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK,
    };
    let mut data = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: both places are valid to write. The result is read only when it is large enough,
    // and freed once.
    unsafe {
        let found = WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut data,
            &mut size,
        );
        if found == 0 || data.is_null() {
            // Not knowing must not leave a locked computer open to control.
            return true;
        }
        let mut locked = true;
        if size as usize >= size_of::<WTSINFOEXW>() {
            let info = data.cast::<WTSINFOEXW>().read_unaligned();
            let flags = info.Data.WTSInfoExLevel1.SessionFlags;
            locked = info.Level != 1 || flags != WTS_SESSIONSTATE_UNLOCK as i32;
        }
        WTSFreeMemory(data.cast());
        locked
    }
}

#[cfg(target_os = "macos")]
pub fn screen_locked() -> bool {
    use std::ffi::{c_char, c_void};
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
        fn CFRelease(value: *const c_void);
        static kCFBooleanTrue: *const c_void;
    }
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: Both created objects are checked for null and released once. The looked-up
    // value is borrowed from the dictionary and only compared by address, which is valid
    // because Core Foundation booleans are singletons.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            // No graphical session, so nobody is at the screen.
            return true;
        }
        let key =
            CFStringCreateWithCString(std::ptr::null(), c"CGSSessionScreenIsLocked".as_ptr(), UTF8);
        let locked = !key.is_null() && CFDictionaryGetValue(session, key) == kCFBooleanTrue;
        if !key.is_null() {
            CFRelease(key);
        }
        CFRelease(session);
        locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchecked_is_distinct_from_denied() {
        assert_eq!(Access::Unchecked.to_string(), "not checked");
        assert_ne!(
            Access::Unchecked.to_string(),
            Access::NotGranted.to_string()
        );
    }
}
