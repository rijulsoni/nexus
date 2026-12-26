//! How full the battery of this computer is.

/// In percent, and whether it is plugged in. Absent without a battery.
#[cfg(target_os = "macos")]
pub fn battery() -> Option<(u8, bool)> {
    let output = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output();
    parsed(&String::from_utf8_lossy(&output.ok()?.stdout))
}

#[cfg(target_os = "macos")]
fn parsed(said: &str) -> Option<(u8, bool)> {
    // A mouse or an emergency supply can have a battery too.
    let own = said.lines().find(|line| line.contains("InternalBattery"))?;
    let (before, _) = own.split_once('%')?;
    let percent: u8 = before.split_whitespace().last()?.parse().ok()?;
    (percent <= 100).then(|| (percent, said.contains("'AC Power'")))
}

#[cfg(windows)]
pub fn battery() -> Option<(u8, bool)> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    const NONE: u8 = 128;
    const UNKNOWN: u8 = 255;
    // SAFETY: plain numbers, for which zero is fine.
    let mut now: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: writes only this.
    if unsafe { GetSystemPowerStatus(&mut now) } == 0 {
        return None;
    }
    let there = now.BatteryFlag != UNKNOWN && now.BatteryFlag & NONE == 0;
    // 255 when it is not known.
    (there && now.BatteryLifePercent <= 100)
        .then_some((now.BatteryLifePercent, now.ACLineStatus == 1))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn only_the_battery_inside_counts() {
        let plugged = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=23134307)\t85%; charging; 1:02 remaining present: true\n";
        assert_eq!(parsed(plugged), Some((85, true)));
        let away = "Now drawing from 'Battery Power'\n -Mouse (id=1)\t12%; discharging\n -InternalBattery-0 (id=2)\t100%; discharging; (no estimate) present: true\n";
        assert_eq!(parsed(away), Some((100, false)));
        assert_eq!(parsed("Now drawing from 'AC Power'\n"), None);
        assert_eq!(parsed(""), None);
    }
}
