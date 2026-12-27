//! How busy this computer is, so that someone elsewhere sees whether it or the network is slow.
use std::time::Duration;

/// How long the processor is watched.
const WATCHED: Duration = Duration::from_millis(700);

/// All but the first in bytes. A part that the system does not tell is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// How much of all processors is in use, in percent.
    pub processor: u8,
    pub memory_used: u64,
    pub memory: u64,
    pub disk_free: u64,
    pub disk: u64,
}

/// Takes a moment, because the processor has to be watched.
pub fn health() -> Health {
    let before = system::ticks();
    std::thread::sleep(WATCHED);
    let (memory_used, memory) = system::memory().unwrap_or_default();
    let (disk_free, disk) = system::disk().unwrap_or_default();
    Health {
        processor: before.zip(system::ticks()).map_or(0, busy),
        memory_used: memory_used.min(memory),
        memory,
        disk_free: disk_free.min(disk),
        disk,
    }
}

/// Of the idle and of all ticks before and after, how much was not idle, in percent.
fn busy(((idle, all), (idle_now, all_now)): ((u64, u64), (u64, u64))) -> u8 {
    let all = all_now.saturating_sub(all);
    let idle = idle_now.saturating_sub(idle).min(all);
    // Not more than 100.
    ((all - idle) * 100).checked_div(all).unwrap_or(0) as u8
}

#[cfg(target_os = "macos")]
mod system {
    use std::{mem::size_of, sync::OnceLock};

    extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics64(host: u32, kind: i32, into: *mut i32, count: *mut u32) -> i32;
    }
    const PROCESSORS: i32 = 3;
    const MEMORY: i32 = 4;

    /// # Safety
    /// `T` must be made of integers only, and be what the system writes for `kind`.
    unsafe fn ask<T: Copy>(kind: i32) -> Option<T> {
        // Each call would keep another reference to it.
        static HOST: OnceLock<u32> = OnceLock::new();
        // SAFETY: takes nothing.
        let host = *HOST.get_or_init(|| unsafe { mach_host_self() });
        // SAFETY: integers may be zero.
        let mut found: T = unsafe { std::mem::zeroed() };
        let mut count = (size_of::<T>() / size_of::<i32>()) as u32;
        // SAFETY: writes at most `count` numbers, which is how many fit.
        let failed = unsafe { host_statistics64(host, kind, (&raw mut found).cast(), &mut count) };
        (failed == 0).then_some(found)
    }

    /// Idle, and all.
    pub fn ticks() -> Option<(u64, u64)> {
        // SAFETY: user, system, idle and nice.
        let ticks = unsafe { ask::<[u32; 4]>(PROCESSORS) }?;
        Some((
            ticks[2].into(),
            ticks.iter().map(|&one| u64::from(one)).sum(),
        ))
    }

    /// As the Activity Monitor counts it, without what is only kept in case it is needed again.
    pub fn memory() -> Option<(u64, u64)> {
        // SAFETY: that structure belongs to this kind.
        let pages = unsafe { ask::<libc::vm_statistics64>(MEMORY) }?;
        let own = u64::from(pages.internal_page_count).saturating_sub(pages.purgeable_count.into());
        let used = own + u64::from(pages.wire_count) + u64::from(pages.compressor_page_count);
        // SAFETY: only asks for a number.
        let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let mut all = 0u64;
        let mut size = size_of::<u64>();
        // SAFETY: the name ends with a zero, and the number that is written fits.
        let failed = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut all).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (failed == 0).then_some((used * page, all))
    }

    pub fn disk() -> Option<(u64, u64)> {
        // SAFETY: made of integers, which may be zero.
        let mut found: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: the name ends with a zero, and only this is written.
        if unsafe { libc::statfs(c"/".as_ptr(), &mut found) } != 0 {
            return None;
        }
        let block = u64::from(found.f_bsize);
        Some((found.f_bavail * block, found.f_blocks * block))
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    };

    /// Idle, and all.
    pub fn ticks() -> Option<(u64, u64)> {
        const NONE: FILETIME = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut idle, mut kernel, mut user) = (NONE, NONE, NONE);
        // SAFETY: writes only these three.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let number =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        // The idle time is part of the kernel's.
        Some((number(idle), number(kernel) + number(user)))
    }

    pub fn memory() -> Option<(u64, u64)> {
        // SAFETY: made of integers, which may be zero.
        let mut found: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        found.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: writes only this, whose length is set.
        let done = unsafe { GlobalMemoryStatusEx(&mut found) } != 0;
        done.then(|| {
            let used = found.ullTotalPhys.saturating_sub(found.ullAvailPhys);
            (used, found.ullTotalPhys)
        })
    }

    /// The one with Windows on it.
    pub fn disk() -> Option<(u64, u64)> {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let name: Vec<u16> = format!("{drive}\\\0").encode_utf16().collect();
        let (mut free, mut all) = (0, 0);
        // SAFETY: the name ends with a zero, only the two numbers are written, and the third may
        // be left out.
        let done = unsafe {
            GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut all, std::ptr::null_mut())
        };
        (done != 0).then_some((free, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_idle_was_busy() {
        assert_eq!(busy(((0, 0), (75, 100))), 25);
        assert_eq!(busy(((10, 20), (10, 120))), 100);
        assert_eq!(busy(((5, 9), (5, 9))), 0);
        // The Mac's counters begin again after a while.
        assert_eq!(busy(((90, 100), (5, 10))), 0);
        assert_eq!(busy(((0, 0), (90, 80))), 0);
    }

    #[test]
    fn this_computer_has_memory_and_a_disk() {
        let now = health();
        assert!(now.processor <= 100);
        assert!(now.memory > 1 << 30 && now.memory_used > 0 && now.memory_used <= now.memory);
        assert!(now.disk > 1 << 30 && now.disk_free <= now.disk);
    }
}
