//! What differs between operating systems: permission checks, the screen lock and input.
//! Checking a permission does not imply a working adapter.
use std::fmt;

pub mod keys;
#[cfg(target_os = "macos")]
mod mac_capture;
#[cfg(target_os = "macos")]
mod mac_input;
#[cfg(target_os = "macos")]
pub use mac_capture::{Capture, Ended};
#[cfg(target_os = "macos")]
pub use mac_input::MacInjector;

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
#[cfg(not(target_os = "macos"))]
pub fn screen_locked() -> bool {
    false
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
