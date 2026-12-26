//! Puts files where the user can get them back from. Nothing is ever deleted for good here.
use std::path::Path;

#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let name = path.to_str().ok_or("this name cannot be used")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(name));
    // A disk without a Trash is an error, and then the file stays.
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| error.localizedDescription().to_string())
}

#[cfg(windows)]
pub fn trash(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Storage::FileSystem::GetDriveTypeW,
        UI::Shell::{
            SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
        },
    };
    const FIXED: u32 = 3;
    let root: Vec<u16> = path
        .components()
        .next()
        .map(|disk| disk.as_os_str().to_owned())
        .unwrap_or_default()
        .encode_wide()
        .chain("\\\0".encode_utf16())
        .collect();
    // Other disks have no Recycle Bin, and Windows would delete the file for good.
    // SAFETY: the text ends with a zero.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != FIXED {
        return Err("this disk has no Recycle Bin, so nothing was deleted".into());
    }
    // A list that ends with an empty name.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: plain values, for which zero is allowed.
    let mut order: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    order.wFunc = FO_DELETE;
    order.pFrom = from.as_ptr();
    // What does not fit into the Recycle Bin makes Windows ask the user there.
    order.fFlags =
        (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING)
            as u16;
    // SAFETY: `order` and the list outlive the call.
    let result = unsafe { SHFileOperationW(&mut order) };
    if result != 0 || order.fAnyOperationsAborted != 0 {
        return Err("Windows did not move it to the Recycle Bin. It may be in use".into());
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_there_cannot_be_put_away() {
        let none = std::env::temp_dir().join("nexus-no-such-file");
        assert!(!trash(&none).unwrap_err().is_empty());
    }
}
