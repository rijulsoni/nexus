//! Opens NEXUS when the user logs in. Only for this user, and only once they turned it on.

/// Tells a NEXUS that was opened this way to stay out of sight.
pub const BACKGROUND: &str = "--background";

#[cfg(target_os = "macos")]
mod live {
    use super::BACKGROUND;
    use std::{
        io::{Error, ErrorKind},
        path::{Path, PathBuf},
    };

    fn file() -> Result<PathBuf, Error> {
        let home = std::env::var_os("HOME").ok_or_else(|| Error::other("no home folder"))?;
        Ok(PathBuf::from(home).join("Library/LaunchAgents/org.nexus.desktop.plist"))
    }
    /// The app this program is part of.
    fn bundle() -> Option<PathBuf> {
        let program = std::env::current_exe().ok()?;
        let mut folders = program.ancestors();
        folders
            .find(|path| path.extension().is_some_and(|kind| kind == "app"))
            .map(Path::to_owned)
    }
    pub(super) fn agent(bundle: &Path) -> String {
        let path = bundle.to_string_lossy();
        let path = path
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>org.nexus.desktop</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/bin/open</string>
    <string>-g</string>
    <string>{path}</string>
    <string>--args</string>
    <string>{BACKGROUND}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
        )
    }
    /// False when it would open a NEXUS in another place.
    pub fn is_on() -> bool {
        let (Ok(file), Some(bundle)) = (file(), bundle()) else {
            return false;
        };
        std::fs::read_to_string(file).is_ok_and(|text| text == agent(&bundle))
    }
    pub fn set(on: bool) -> Result<(), Error> {
        let file = file()?;
        if on {
            let bundle = bundle().ok_or_else(|| Error::other("this NEXUS is not an app"))?;
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            return std::fs::write(file, agent(&bundle));
        }
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod live {
    use super::BACKGROUND;
    use std::io::Error;
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
            RRF_RT_REG_SZ,
        },
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }
    fn place() -> (Vec<u16>, Vec<u16>) {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Run";
        (wide(key), wide("NEXUS"))
    }
    fn command() -> Result<Vec<u16>, Error> {
        let program = std::env::current_exe()?;
        Ok(wide(&format!("\"{}\" {BACKGROUND}", program.display())))
    }
    /// False when it would open a NEXUS in another place.
    pub fn is_on() -> bool {
        let Ok(wanted) = command() else {
            return false;
        };
        let (key, name) = place();
        let mut found = vec![0u16; wanted.len()];
        let mut size = (found.len() * 2) as u32;
        // SAFETY: texts that end in zero, and a place as large as `size` says.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                found.as_mut_ptr().cast(),
                &mut size,
            )
        };
        status == ERROR_SUCCESS && found == wanted
    }
    pub fn set(on: bool) -> Result<(), Error> {
        let (key, name) = place();
        let status = if on {
            let command = command()?;
            // SAFETY: texts that end in zero, with their true size.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    command.as_ptr().cast(),
                    (command.len() * 2) as u32,
                )
            }
        } else {
            // SAFETY: texts that end in zero.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
        };
        match status {
            ERROR_SUCCESS => Ok(()),
            ERROR_FILE_NOT_FOUND if !on => Ok(()),
            status => Err(Error::from_raw_os_error(status as i32)),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod live {
    pub fn is_on() -> bool {
        false
    }
    pub fn set(_: bool) -> Result<(), std::io::Error> {
        Err(std::io::Error::other(
            "this works only on macOS and Windows",
        ))
    }
}

pub use live::{is_on, set};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn macos_understands_the_file_whatever_the_folder_is_called() {
        let path = std::env::temp_dir().join(format!("nexus-agent-{}.plist", std::process::id()));
        let text = super::live::agent("/Users/a & b/<x>/NEXUS.app".as_ref());
        std::fs::write(&path, text).unwrap();
        let output = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.2", "raw"])
            .arg(&path)
            .output()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(output.stdout, b"/Users/a & b/<x>/NEXUS.app\n");
    }
}
