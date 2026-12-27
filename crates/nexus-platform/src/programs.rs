//! The programs that are open here, how much each takes, and closing one that hangs.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long the processor is watched.
const WATCHED: Duration = Duration::from_millis(700);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Its process.
    pub id: u32,
    pub name: String,
    /// How much of all processors it uses, with its helpers, in percent.
    pub processor: u8,
    /// The same in bytes. 0 if the system does not tell.
    pub memory: u64,
    /// It does not answer the system. Only Windows says so.
    pub stuck: bool,
}

struct Open {
    id: u32,
    name: String,
    stuck: bool,
}
/// As it is shown elsewhere, where some characters are left out. It has to fit when it comes back.
fn plain(name: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    name.chars().filter(|c| !odd(*c)).take(100).collect()
}
/// What one process took so far.
#[derive(Clone, Copy, Debug, Default)]
struct Use {
    parent: u32,
    /// When it began. Only good for comparing.
    born: u64,
    busy: Duration,
    memory: u64,
}

/// Those with a window or in the Dock, without NEXUS and the desktop itself. Takes a moment,
/// because the processor has to be watched.
pub fn programs() -> Vec<Program> {
    let before = system::processes();
    let begin = Instant::now();
    std::thread::sleep(WATCHED);
    let after = system::processes();
    let took = begin.elapsed();
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    tally(system::open(), &before, &after, took * processors as u32)
}

/// Asks a program to close, which may ask someone there about unsaved work, or ends it at once.
/// The name has to fit, because the number may belong to another one by now.
pub fn close(id: u32, name: &str, force: bool) -> Result<(), String> {
    let known = system::open();
    if !known.iter().any(|open| open.id == id && open.name == name) {
        return Err("that program is not open any more".into());
    }
    system::close(id, force)
}

/// Each process counts for the nearest open program that started it.
fn tally(
    open: Vec<Open>,
    before: &HashMap<u32, Use>,
    after: &HashMap<u32, Use>,
    time: Duration,
) -> Vec<Program> {
    let mut sums: HashMap<u32, (Duration, u64)> = open
        .iter()
        .map(|one| (one.id, Default::default()))
        .collect();
    for (&id, now) in after {
        let Some(owner) = owner(id, after, |id| sums.contains_key(&id)) else {
            continue;
        };
        let earlier = before.get(&id).filter(|then| then.born == now.born);
        let busy = now
            .busy
            .saturating_sub(earlier.map_or(now.busy, |then| then.busy));
        if let Some(sum) = sums.get_mut(&owner) {
            sum.0 += busy;
            sum.1 += now.memory;
        }
    }
    let mut all: Vec<_> = open
        .into_iter()
        .map(|one| {
            let (busy, memory) = sums.get(&one.id).copied().unwrap_or_default();
            let part = busy.as_secs_f64() / time.as_secs_f64().max(0.001);
            Program {
                id: one.id,
                name: one.name,
                processor: (part * 100.).round().min(100.) as u8,
                memory,
                stuck: one.stuck,
            }
        })
        .collect();
    all.sort_by_cached_key(|one| (one.name.to_lowercase(), one.id));
    all
}
fn owner(mut id: u32, all: &HashMap<u32, Use>, is_open: impl Fn(u32) -> bool) -> Option<u32> {
    for _ in 0..32 {
        if is_open(id) {
            return Some(id);
        }
        let now = all.get(&id)?;
        // The number of a parent that ended may belong to a younger process.
        let parent = all.get(&now.parent)?;
        if now.parent == id || parent.born > now.born {
            return None;
        }
        id = now.parent;
    }
    None
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Open, Use};
    use objc2::{msg_send, rc::Retained};
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
    use std::{collections::HashMap, mem::size_of, time::Duration};

    fn apps() -> Vec<(u32, String, Retained<NSRunningApplication>)> {
        let all = NSWorkspace::sharedWorkspace().runningApplications();
        let mut found = Vec::new();
        for app in all.iter() {
            // SAFETY: that method takes nothing and returns this.
            let id: i32 = unsafe { msg_send![&*app, processIdentifier] };
            let Ok(id) = u32::try_from(id) else { continue };
            let finder = app
                .bundleIdentifier()
                .is_some_and(|name| name.to_string() == "com.apple.finder");
            let shown = app.activationPolicy() == NSApplicationActivationPolicy::Regular;
            if !shown || finder || id == std::process::id() || app.isTerminated() {
                continue;
            }
            if let Some(name) = app.localizedName() {
                found.push((id, super::plain(&name.to_string()), app));
            }
        }
        found
    }
    pub fn open() -> Vec<Open> {
        let open = |(id, name, _)| Open {
            id,
            name,
            stuck: false,
        };
        objc2::rc::autoreleasepool(|_| apps().into_iter().map(open).collect())
    }
    pub fn close(id: u32, force: bool) -> Result<(), String> {
        objc2::rc::autoreleasepool(|_| {
            let all = apps();
            let (_, _, app) = all
                .iter()
                .find(|(one, ..)| *one == id)
                .ok_or("that program is not open any more")?;
            let told = if force {
                app.forceTerminate()
            } else {
                app.terminate()
            };
            told.then_some(())
                .ok_or_else(|| "macOS does not let NEXUS close that program".into())
        })
    }

    /// How many nanoseconds one tick of the processor times takes, as a fraction.
    fn tick() -> (u64, u64) {
        #[repr(C)]
        struct Base {
            up: u32,
            down: u32,
        }
        extern "C" {
            fn mach_timebase_info(into: *mut Base) -> i32;
        }
        let mut base = Base { up: 1, down: 1 };
        // SAFETY: writes only these two numbers.
        unsafe { mach_timebase_info(&mut base) };
        (base.up.max(1).into(), base.down.max(1).into())
    }
    pub fn processes() -> HashMap<u32, Use> {
        // SAFETY: without room it only says how many there are.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        // Some more may start meanwhile.
        let mut ids = vec![0i32; usize::try_from(count).unwrap_or(0) + 64];
        let room = (ids.len() * size_of::<i32>()) as i32;
        // SAFETY: writes at most so many bytes.
        let count = unsafe { libc::proc_listallpids(ids.as_mut_ptr().cast(), room) };
        ids.truncate(usize::try_from(count).unwrap_or(0));
        let tick = tick();
        ids.into_iter()
            .filter_map(|id| Some((u32::try_from(id).ok()?, look(id, tick)?)))
            .collect()
    }
    /// Nothing for a process of another user.
    fn look(id: i32, (up, down): (u64, u64)) -> Option<Use> {
        // SAFETY: made of integers, which may be zero.
        let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: writes at most that structure, which belongs to this question.
        let written = unsafe {
            libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut about).cast(), size)
        };
        if written != size {
            return None;
        }
        // SAFETY: made of integers, which may be zero.
        let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        // SAFETY: writes that structure, which belongs to this version.
        let failed =
            unsafe { libc::proc_pid_rusage(id, libc::RUSAGE_INFO_V2, (&raw mut usage).cast()) };
        if failed != 0 {
            return None;
        }
        let ticks = u128::from(usage.ri_user_time) + u128::from(usage.ri_system_time);
        let busy = ticks * u128::from(up) / u128::from(down);
        Some(Use {
            parent: about.pbi_ppid,
            born: about.pbi_start_tvsec * 1_000_000 + about.pbi_start_tvusec,
            busy: Duration::from_nanos(u64::try_from(busy).ok()?),
            memory: usage.ri_phys_footprint,
        })
    }
}

#[cfg(windows)]
mod system {
    use super::{Open, Use};
    use std::{collections::HashMap, path::Path, ptr::null_mut, time::Duration};
    use windows_sys::{
        core::BOOL,
        Win32::{
            Foundation::{
                CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, HWND,
                INVALID_HANDLE_VALUE, LPARAM,
            },
            Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                    TH32CS_SNAPPROCESS,
                },
                ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
                Threading::{
                    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
                    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                },
            },
            UI::WindowsAndMessaging::{
                EnumChildWindows, EnumWindows, GetWindow, GetWindowLongW, GetWindowTextLengthW,
                GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible, PostMessageW,
                GWL_EXSTYLE, GW_OWNER, WM_CLOSE, WS_EX_TOOLWINDOW,
            },
        },
    };

    /// Closes itself.
    struct Process(HANDLE);
    impl Process {
        fn open(id: u32, access: u32) -> Option<Self> {
            // SAFETY: only takes numbers.
            let handle = unsafe { OpenProcess(access, 0, id) };
            (!handle.is_null()).then_some(Self(handle))
        }
        fn path(&self) -> Option<String> {
            let mut name = [0u16; 1024];
            let mut length = name.len() as u32;
            // SAFETY: writes at most so many characters.
            let done =
                unsafe { QueryFullProcessImageNameW(self.0, 0, name.as_mut_ptr(), &mut length) };
            (done != 0).then(|| String::from_utf16_lossy(&name[..length as usize]))
        }
    }
    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: it was opened here and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    unsafe extern "system" fn gather(window: HWND, into: LPARAM) -> BOOL {
        // SAFETY: `windows` and `real` pass a list that lives until all were named.
        unsafe { (*(into as *mut Vec<HWND>)).push(window) };
        1
    }
    fn process_of(window: HWND) -> u32 {
        let mut id = 0;
        // SAFETY: writes only this number.
        unsafe { GetWindowThreadProcessId(window, &mut id) };
        id
    }
    /// Those that people see as a program.
    fn windows() -> Vec<HWND> {
        let mut all: Vec<HWND> = Vec::new();
        // SAFETY: the list outlives the call.
        unsafe { EnumWindows(Some(gather), &raw mut all as LPARAM) };
        all.retain(|&window| {
            let mut cloaked = 0u32;
            // SAFETY: these only ask about a window, which may be gone, and write that number.
            unsafe {
                DwmGetWindowAttribute(
                    window,
                    DWMWA_CLOAKED as u32,
                    (&raw mut cloaked).cast(),
                    size_of::<u32>() as u32,
                );
                IsWindowVisible(window) != 0
                    && cloaked == 0
                    && GetWindow(window, GW_OWNER).is_null()
                    && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
                    && GetWindowTextLengthW(window) > 0
            }
        });
        all
    }
    /// Apps from the Store are shown inside a window of Windows itself.
    fn real(window: HWND, frame: u32) -> Option<u32> {
        let mut inside: Vec<HWND> = Vec::new();
        // SAFETY: the list outlives the call.
        unsafe { EnumChildWindows(window, Some(gather), &raw mut inside as LPARAM) };
        inside.into_iter().map(process_of).find(|id| *id != frame)
    }
    fn stem(path: &str) -> String {
        let stem = Path::new(path).file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
    /// Each window with its program.
    fn shown() -> Vec<(HWND, u32, String)> {
        let mut names: HashMap<u32, Option<String>> = HashMap::new();
        let mut found = Vec::new();
        for window in windows() {
            let mut id = process_of(window);
            let path = |id| Process::open(id, PROCESS_QUERY_LIMITED_INFORMATION)?.path();
            let is = |id, name| path(id).is_some_and(|path| stem(&path).eq_ignore_ascii_case(name));
            if is(id, "ApplicationFrameHost") {
                let Some(inside) = real(window, id) else {
                    continue;
                };
                id = inside;
            }
            // The desktop and the taskbar belong to the Explorer.
            if id == 0 || id == std::process::id() || is(id, "explorer") {
                continue;
            }
            let name = names.entry(id).or_insert_with(|| {
                let path = path(id)?;
                Some(super::plain(
                    &described(&path).unwrap_or_else(|| stem(&path)),
                ))
            });
            if let Some(name) = name {
                found.push((window, id, name.clone()));
            }
        }
        found
    }
    pub fn open() -> Vec<Open> {
        let mut all: Vec<Open> = Vec::new();
        for (window, id, name) in shown() {
            // SAFETY: only asks about a window, which may be gone.
            let stuck = unsafe { IsHungAppWindow(window) } != 0;
            match all.iter_mut().find(|one| one.id == id) {
                Some(one) => one.stuck |= stuck,
                None => all.push(Open { id, name, stuck }),
            }
        }
        all
    }
    pub fn close(id: u32, force: bool) -> Result<(), String> {
        // SAFETY: takes nothing. Right after the call that failed.
        let why = || match unsafe { GetLastError() } {
            ERROR_ACCESS_DENIED => "it runs as administrator, so NEXUS cannot close it".to_owned(),
            code => format!("Windows does not close it (error {code})"),
        };
        if force {
            let process = Process::open(id, PROCESS_TERMINATE).ok_or_else(why)?;
            // SAFETY: the process is open for that.
            let done = unsafe { TerminateProcess(process.0, 1) };
            return if done != 0 { Ok(()) } else { Err(why()) };
        }
        let mut result = Err("that program is not open any more".to_owned());
        for (window, ..) in shown().into_iter().filter(|(_, one, _)| *one == id) {
            // SAFETY: only takes numbers, and the window may be gone.
            let done = unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            result = if done != 0 { Ok(()) } else { Err(why()) };
        }
        result
    }

    /// What the maker calls it, such as “Google Chrome”.
    fn described(path: &str) -> Option<String> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let path = wide(path);
        // SAFETY: the name ends with a zero, and nothing is written.
        let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), null_mut()) };
        if size == 0 {
            return None;
        }
        // Numbers of four bytes, because the system wants them to begin at such a place.
        let mut data = vec![0u32; size as usize / 4 + 1];
        // SAFETY: the name ends with a zero, and at most `size` bytes are written.
        if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
            return None;
        }
        let ask = |what: &str| {
            let (mut at, mut length) = (null_mut(), 0u32);
            // SAFETY: both texts are whole, and the answer points into `data`.
            let done = unsafe {
                VerQueryValueW(
                    data.as_ptr().cast(),
                    wide(what).as_ptr(),
                    &mut at,
                    &mut length,
                )
            };
            (done != 0 && !at.is_null() && length > 0).then_some((at.cast::<u16>(), length))
        };
        let (languages, length) = ask("\\VarFileInfo\\Translation")?;
        if length < 4 {
            return None;
        }
        // SAFETY: the first language and its characters take four bytes.
        let (language, page) = unsafe { (*languages, *languages.add(1)) };
        let field = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription");
        let (text, length) = ask(&field)?;
        // SAFETY: for a text the length counts characters.
        let text = unsafe { std::slice::from_raw_parts(text, length as usize) };
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    pub fn processes() -> HashMap<u32, Use> {
        let mut all = HashMap::new();
        // SAFETY: only takes numbers.
        let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if list == INVALID_HANDLE_VALUE {
            return all;
        }
        let list = Process(list);
        // SAFETY: made of integers, which may be zero.
        let mut one: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        one.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: writes only this, whose length is set.
        let mut more = unsafe { Process32FirstW(list.0, &mut one) } != 0;
        while more {
            let id = one.th32ProcessID;
            if let Some(found) = look(id, one.th32ParentProcessID) {
                all.insert(id, found);
            }
            // SAFETY: as above.
            more = unsafe { Process32NextW(list.0, &mut one) } != 0;
        }
        all
    }
    /// Nothing for one that belongs to the system.
    fn look(id: u32, parent: u32) -> Option<Use> {
        const NONE: FILETIME = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let process = Process::open(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let (mut born, mut ended, mut kernel, mut user) = (NONE, NONE, NONE, NONE);
        // SAFETY: writes only these four.
        let done =
            unsafe { GetProcessTimes(process.0, &mut born, &mut ended, &mut kernel, &mut user) };
        if done == 0 {
            return None;
        }
        // SAFETY: made of integers, which may be zero.
        let mut memory: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: writes at most that structure. It stays zero if that fails.
        unsafe { K32GetProcessMemoryInfo(process.0, &mut memory, size) };
        // In steps of 100 ns.
        let number =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Some(Use {
            parent,
            born: number(born),
            busy: Duration::from_nanos((number(kernel) + number(user)).saturating_mul(100)),
            // Without what is shared with others or not in memory now.
            memory: memory.WorkingSetSize.min(memory.PagefileUsage) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_count_for_the_program_that_started_them() {
        let one = |parent, born, busy, memory| Use {
            parent,
            born,
            busy: Duration::from_millis(busy),
            memory,
        };
        let before = HashMap::from([
            (1, one(0, 0, 0, 1)),
            (10, one(1, 5, 100, 10)),
            (11, one(10, 6, 100, 10)),
            (20, one(1, 5, 0, 10)),
            (30, one(10, 7, 900, 10)),
        ]);
        let after = HashMap::from([
            (1, one(0, 0, 500, 1)),
            (10, one(1, 5, 200, 10)),
            (11, one(10, 6, 300, 20)),
            // A helper of a helper that is new, so what it did before is not known.
            (12, one(11, 8, 400, 5)),
            (20, one(1, 5, 0, 7)),
            // Opened from the first one, but a program of its own.
            (30, one(10, 7, 900, 40)),
            // Its parent ended, and a younger process has that number.
            (31, one(30, 3, 50, 99)),
        ]);
        let open = [(10, "b"), (20, "A"), (30, "c"), (40, "gone")];
        let open = open.map(|(id, name)| Open {
            id,
            name: name.into(),
            stuck: id == 20,
        });
        let found = tally(open.into(), &before, &after, Duration::from_secs(1));
        let found: Vec<_> = found
            .iter()
            .map(|one| (&*one.name, one.processor, one.memory, one.stuck))
            .collect();
        let wanted = [
            ("A", 0, 7, true),
            ("b", 30, 35, false),
            ("c", 0, 40, false),
            ("gone", 0, 0, false),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn this_process_is_seen_and_works() {
        let busy = |all: &HashMap<u32, Use>| all[&std::process::id()].busy;
        let before = system::processes();
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(200) {
            std::hint::black_box(begin.elapsed());
        }
        let after = system::processes();
        let took = busy(&after) - busy(&before);
        // Other tests run beside this one.
        assert!(took >= Duration::from_millis(50), "{took:?}");
        assert!(took < Duration::from_secs(60), "{took:?}");
        assert!(after[&std::process::id()].memory > 1 << 20);
    }

    #[test]
    fn only_a_program_that_is_open_is_closed() {
        assert!(programs().iter().all(|one| one.id != std::process::id()));
        for force in [false, true] {
            assert!(close(std::process::id(), "NEXUS", force).is_err());
            assert!(close(0, "", force).is_err());
        }
    }
}
