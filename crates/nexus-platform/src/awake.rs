//! Keeps this computer from going to sleep or locking because nobody touches it.

/// Holds until dropped. Closing the lid or locking by hand still works.
#[cfg(target_os = "macos")]
pub struct Awake(u32);
#[cfg(target_os = "macos")]
impl Awake {
    /// Absent when macOS refuses.
    pub fn start() -> Option<Self> {
        use objc2_core_foundation::CFString;
        #[link(name = "IOKit", kind = "framework")]
        extern "C" {
            fn IOPMAssertionCreateWithName(
                kind: &CFString,
                level: u32,
                name: &CFString,
                id: *mut u32,
            ) -> i32;
        }
        const ON: u32 = 255;
        let kind = CFString::from_static_str("PreventUserIdleDisplaySleep");
        let name = CFString::from_static_str("NEXUS can be used from another computer");
        let mut id = 0;
        // SAFETY: both texts live through the call, and `id` is valid to write.
        let status = unsafe { IOPMAssertionCreateWithName(&kind, ON, &name, &mut id) };
        (status == 0).then_some(Self(id))
    }
}
#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        #[link(name = "IOKit", kind = "framework")]
        extern "C" {
            fn IOPMAssertionRelease(id: u32) -> i32;
        }
        // SAFETY: made by `start` and released once.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

/// Holds until dropped. Closing the lid or locking by hand still works.
#[cfg(windows)]
pub struct Awake(windows_sys::Win32::Foundation::HANDLE);
// SAFETY: a handle that belongs to the process, not to a thread.
#[cfg(windows)]
unsafe impl Send for Awake {}
#[cfg(windows)]
impl Awake {
    /// Absent when Windows refuses.
    pub fn start() -> Option<Self> {
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::{
                Power::{
                    PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
                    PowerSetRequest,
                },
                SystemServices::POWER_REQUEST_CONTEXT_VERSION,
                Threading::{
                    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
                },
            },
        };
        let mut why: Vec<u16> = "NEXUS can be used from another computer\0"
            .encode_utf16()
            .collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: why.as_mut_ptr(),
            },
        };
        // SAFETY: Windows copies the text. The handle is checked, and closed by Drop.
        unsafe {
            let handle = PowerCreateRequest(&context);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let awake = Self(handle);
            let kinds = [PowerRequestDisplayRequired, PowerRequestSystemRequired];
            kinds
                .into_iter()
                .all(|kind| PowerSetRequest(handle, kind) != 0)
                .then_some(awake)
        }
    }
}
#[cfg(windows)]
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: made by `start` and closed once, which also ends what was asked for.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_system_agrees_to_stay_awake() {
        assert!(super::Awake::start().is_some());
    }
}
