//! Locking this computer, putting it to sleep and starting it again. None of it forces programs
//! to close, so one with unsaved work can hold a restart up.

/// Why this computer cannot restart yet. On a Mac someone has to allow it there once, and this
/// makes macOS ask for that.
#[cfg(target_os = "macos")]
pub fn may_restart() -> Result<(), String> {
    match mac::permission(false) {
        0 => Ok(()),
        mac::NOT_ASKED => {
            ask_to_restart();
            Err("macOS now asks on that screen whether NEXUS may control loginwindow. Press Allow there once, then try again".into())
        }
        mac::REFUSED => Err(
            "on that Mac, allow NEXUS to control loginwindow under Privacy & Security, Automation"
                .into(),
        ),
        other => Err(format!("macOS does not let NEXUS restart it ({other})")),
    }
}
#[cfg(windows)]
pub fn may_restart() -> Result<(), String> {
    Ok(())
}

/// Lets macOS ask now, while someone is there to answer. Does nothing once it was answered.
#[cfg(target_os = "macos")]
pub fn ask_to_restart() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    // Waits for the answer.
    std::thread::spawn(|| {
        mac::permission(true);
        ASKING.store(false, Ordering::SeqCst);
    });
}

#[cfg(target_os = "macos")]
pub fn restart() -> Result<(), String> {
    mac::send_restart()
}
/// Goes by the shortcut of the Apple menu.
#[cfg(target_os = "macos")]
pub fn lock() -> Result<(), String> {
    use nexus_control::{Injector, Press};
    const KEYS: [u32; 3] = [0xe0, 0xe3, 0x14]; // Control, Command and Q
    let mut keyboard = crate::SystemInjector::default();
    let mut done = Ok(());
    for key in KEYS {
        done = done.and(keyboard.key(key, Press::Down));
    }
    for key in KEYS.into_iter().rev() {
        done = done.and(keyboard.key(key, Press::Up));
    }
    done
}
#[cfg(target_os = "macos")]
pub fn sleep() -> Result<(), String> {
    let done = std::process::Command::new("/usr/bin/pmset")
        .arg("sleepnow")
        .stdout(std::process::Stdio::null())
        .status();
    match done {
        Ok(status) if status.success() => Ok(()),
        _ => Err("macOS did not go to sleep".into()),
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    pub const REFUSED: i32 = -1743;
    pub const NOT_ASKED: i32 = -1744;
    const CORE: u32 = u32::from_be_bytes(*b"aevt");
    const RESTART: u32 = u32::from_be_bytes(*b"rest");
    const BUNDLE: u32 = u32::from_be_bytes(*b"bund");
    /// The program that logs people in and out.
    const TARGET: &[u8] = b"com.apple.loginwindow";
    const NO_REPLY: i32 = 1;
    const USUAL_TIME: i64 = -1;
    const ANY_RETURN: i16 = -1;

    #[repr(C, packed(2))]
    struct Desc {
        kind: u32,
        data: *mut c_void,
    }
    impl Desc {
        const EMPTY: Self = Self {
            kind: u32::from_be_bytes(*b"null"),
            data: std::ptr::null_mut(),
        };
    }
    impl Drop for Desc {
        fn drop(&mut self) {
            // SAFETY: made by the functions below, or empty, which is allowed.
            unsafe { AEDisposeDesc(self) };
        }
    }
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn AECreateDesc(kind: u32, data: *const c_void, size: isize, result: *mut Desc) -> i16;
        fn AEDisposeDesc(desc: *mut Desc) -> i16;
        fn AECreateAppleEvent(
            class: u32,
            id: u32,
            target: *const Desc,
            return_id: i16,
            transaction: i32,
            result: *mut Desc,
        ) -> i16;
        fn AESendMessage(event: *const Desc, reply: *mut Desc, mode: i32, time: i64) -> i32;
        fn AEDeterminePermissionToAutomateTarget(
            target: *const Desc,
            class: u32,
            id: u32,
            ask: u8,
        ) -> i32;
    }

    fn target() -> Desc {
        let mut desc = Desc::EMPTY;
        // SAFETY: the text is copied. The result stays empty when this fails.
        unsafe {
            AECreateDesc(
                BUNDLE,
                TARGET.as_ptr().cast(),
                TARGET.len() as isize,
                &mut desc,
            )
        };
        desc
    }

    /// 0 when it may restart this Mac. With `ask` it waits for someone to answer.
    pub fn permission(ask: bool) -> i32 {
        // SAFETY: the target outlives the call.
        unsafe { AEDeterminePermissionToAutomateTarget(&target(), CORE, RESTART, ask.into()) }
    }

    fn event() -> Result<Desc, String> {
        let mut event = Desc::EMPTY;
        // SAFETY: the target is copied, and the result is checked.
        let made =
            unsafe { AECreateAppleEvent(CORE, RESTART, &target(), ANY_RETURN, 0, &mut event) };
        match made {
            0 => Ok(event),
            other => Err(format!("macOS did not make the event ({other})")),
        }
    }

    pub fn send_restart() -> Result<(), String> {
        let (event, mut reply) = (event()?, Desc::EMPTY);
        // SAFETY: both outlive the call.
        match unsafe { AESendMessage(&event, &mut reply, NO_REPLY, USUAL_TIME) } {
            0 => Ok(()),
            other => Err(format!("macOS did not restart ({other})")),
        }
    }

    #[cfg(test)]
    mod tests {
        /// Neither asks anyone nor sends anything.
        #[test]
        fn the_event_can_be_made_and_macos_knows_the_target() {
            let event = super::event().unwrap();
            assert_eq!({ event.kind }, u32::from_be_bytes(*b"aevt"));
            let known = [0, super::REFUSED, super::NOT_ASKED];
            let answer = super::permission(false);
            assert!(known.contains(&answer), "{answer}");
        }
    }
}

#[cfg(windows)]
pub fn restart() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let folder = std::env::var_os("SystemRoot").ok_or("Windows was not found")?;
    let program = std::path::Path::new(&folder).join("System32\\shutdown.exe");
    // A time other than 0 would close programs by force.
    let done = std::process::Command::new(program)
        .args(["/r", "/t", "0"])
        .creation_flags(NO_WINDOW)
        .status();
    match done {
        Ok(status) if status.success() => Ok(()),
        _ => Err("Windows did not restart".into()),
    }
}
#[cfg(windows)]
pub fn lock() -> Result<(), String> {
    // SAFETY: takes no argument.
    match unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } {
        0 => Err("Windows did not lock".into()),
        _ => Ok(()),
    }
}
#[cfg(windows)]
pub fn sleep() -> Result<(), String> {
    // SAFETY: plain values: sleep and not hibernate, and let programs that wake it up do so.
    if unsafe { windows_sys::Win32::System::Power::SetSuspendState(false, false, false) } {
        Ok(())
    } else {
        Err("this PC cannot sleep".into())
    }
}
