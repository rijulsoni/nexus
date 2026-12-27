//! One shortcut that reaches NEXUS whatever program is in front. The system hands over only these
//! keys, so nothing else that is typed is seen, and no permission is needed.
use std::sync::{Mutex, MutexGuard, OnceLock};

/// How many there are to choose from, beginning with 1.
pub const CHOICES: u32 = 3;

static PRESSED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static NOW: Mutex<Option<system::Taken>> = Mutex::new(None);

/// What to do when it is pressed. Only the first call counts. It must be quick.
pub fn on_press(act: impl Fn() + Send + Sync + 'static) {
    let _ = PRESSED.set(Box::new(act));
}
fn pressed() {
    if let Some(act) = PRESSED.get() {
        act();
    }
}

/// Takes the place of the one before. 0 is none. On a Mac only from the main thread.
pub fn choose(number: u32) -> Result<(), String> {
    let mut now: MutexGuard<_> = NOW.lock().unwrap_or_else(|error| error.into_inner());
    // First, because the same one cannot be taken twice.
    drop(now.take());
    if (1..=CHOICES).contains(&number) {
        *now = Some(system::Taken::new(number)?);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod system {
    use std::{ffi::c_void, ptr::null_mut, sync::OnceLock};

    type Ref = *mut c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Id {
        whose: u32,
        number: u32,
    }
    #[repr(C)]
    struct Kind {
        class: u32,
        kind: u32,
    }
    type Handler = extern "C" fn(Ref, Ref, *mut c_void) -> i32;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn GetApplicationEventTarget() -> Ref;
        fn InstallEventHandler(
            target: Ref,
            handler: Handler,
            count: usize,
            kinds: *const Kind,
            data: *mut c_void,
            made: *mut Ref,
        ) -> i32;
        fn RegisterEventHotKey(
            code: u32,
            modifiers: u32,
            id: Id,
            target: Ref,
            options: u32,
            made: *mut Ref,
        ) -> i32;
        fn UnregisterEventHotKey(made: Ref) -> i32;
    }
    const OURS: u32 = u32::from_be_bytes(*b"NXUS");
    const KEYBOARD: Kind = Kind {
        class: u32::from_be_bytes(*b"keyb"),
        kind: 5,
    };
    const SHIFT: u32 = 0x200;
    const OPTION: u32 = 0x800;
    const CONTROL: u32 = 0x1000;
    const N: u32 = 0x2D;
    const SPACE: u32 = 0x31;

    extern "C" fn came(_: Ref, _: Ref, _: *mut c_void) -> i32 {
        super::pressed();
        0
    }

    pub struct Taken(Ref);
    // SAFETY: only a name for the shortcut. It is used on the main thread.
    unsafe impl Send for Taken {}
    impl Taken {
        pub fn new(number: u32) -> Result<Self, String> {
            let (code, modifiers) = match number {
                1 => (N, CONTROL | OPTION),
                2 => (SPACE, CONTROL | OPTION),
                _ => (SPACE, CONTROL | SHIFT),
            };
            // Stays for as long as the program runs.
            static HANDLED: OnceLock<bool> = OnceLock::new();
            // SAFETY: one valid kind, a function that lives forever, and no data.
            let handled = *HANDLED.get_or_init(|| unsafe {
                let target = GetApplicationEventTarget();
                InstallEventHandler(target, came, 1, &KEYBOARD, null_mut(), null_mut()) == 0
            });
            let mut made = null_mut();
            let id = Id {
                whose: OURS,
                number,
            };
            // SAFETY: plain values and a valid place for the result.
            let failed = !handled
                || unsafe {
                    let target = GetApplicationEventTarget();
                    RegisterEventHotKey(code, modifiers, id, target, 0, &mut made)
                } != 0;
            if failed || made.is_null() {
                return Err("macOS did not give NEXUS these keys. Choose others".into());
            }
            Ok(Self(made))
        }
    }
    impl Drop for Taken {
        fn drop(&mut self) {
            // SAFETY: made by the system, and given back once.
            unsafe { UnregisterEventHotKey(self.0) };
        }
    }
}

#[cfg(windows)]
mod system {
    use std::{ptr::null_mut, sync::mpsc, thread::JoinHandle};
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE,
            },
            WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT},
        },
    };

    const N: u32 = b'N' as u32;

    /// Windows tells the thread that asked, so it needs one of its own.
    pub struct Taken {
        thread: u32,
        waiting: Option<JoinHandle<()>>,
    }
    impl Taken {
        pub fn new(number: u32) -> Result<Self, String> {
            let (key, modifiers) = match number {
                1 => (N, MOD_CONTROL | MOD_ALT),
                2 => (VK_SPACE.into(), MOD_CONTROL | MOD_ALT),
                _ => (VK_SPACE.into(), MOD_CONTROL | MOD_SHIFT),
            };
            let (tell, told) = mpsc::channel();
            let waiting = std::thread::spawn(move || {
                // SAFETY: plain values. Windows gives the keys back when the thread ends.
                let taken =
                    unsafe { RegisterHotKey(null_mut(), 1, modifiers | MOD_NOREPEAT, key) } != 0;
                // SAFETY: takes nothing.
                let _ = tell.send(taken.then(|| unsafe { GetCurrentThreadId() }));
                let mut message = MSG::default();
                // SAFETY: a valid place for messages to this thread. 0 and less end it.
                while taken && unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
                    if message.message == WM_HOTKEY {
                        super::pressed();
                    }
                }
            });
            match told.recv() {
                Ok(Some(thread)) => Ok(Self {
                    thread,
                    waiting: Some(waiting),
                }),
                _ => Err("another program uses these keys already. Choose others".into()),
            }
        }
    }
    impl Drop for Taken {
        fn drop(&mut self) {
            // SAFETY: plain values. The thread has a queue, since it registered for messages.
            let told = unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) } != 0;
            if let Some(waiting) = self.waiting.take().filter(|_| told) {
                let _ = waiting.join();
            }
        }
    }
}
