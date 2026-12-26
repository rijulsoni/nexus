//! Opens a page in the browser, for a link that someone else sent. Nothing but pages.

const LONGEST: usize = 2_000;

/// The system would open anything for other kinds of links: programs, files, settings.
fn is_page(link: &str) -> bool {
    let rest = ["https://", "http://"]
        .iter()
        .find_map(|start| link.strip_prefix(start));
    let named = rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()));
    // Browsers write everything else as %, so its lack is no loss.
    named && link.len() <= LONGEST && link.bytes().all(|c| c.is_ascii_graphic() && c != b'"')
}

pub fn open(link: &str) -> Result<(), String> {
    if !is_page(link) {
        return Err("NEXUS opens only links to pages".into());
    }
    #[cfg(target_os = "macos")]
    {
        let opened = std::process::Command::new("/usr/bin/open")
            .arg(link)
            .spawn();
        opened.map(drop).map_err(|error| error.to_string())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
        let (what, link) = (wide("open"), wide(link));
        let none = std::ptr::null();
        // SAFETY: both texts end with a zero and outlive the call.
        let done = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                what.as_ptr(),
                link.as_ptr(),
                none,
                none,
                SW_SHOWNORMAL,
            )
        };
        // Up to 32 is the number of an error.
        if done as usize > 32 {
            Ok(())
        } else {
            Err("Windows found no browser".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_are_opened() {
        for good in [
            "https://example.com/a?b=1&c=%20#d",
            "http://192.0.2.1:8080/",
        ] {
            assert!(is_page(good), "{good}");
        }
        let long = format!("https://x/{}", "x".repeat(LONGEST));
        for bad in [
            "",
            "https://",
            "https:///x",
            "https://-x",
            "file:///etc/passwd",
            "HTTPS//x",
            "javascript:alert(1)",
            "ms-settings:display",
            "C:\\x.exe",
            "https://x/a b",
            "https://x/\"b",
            "https://x/\n",
            "https://exämple.com",
            &long,
        ] {
            assert!(!is_page(bad), "{bad}");
        }
    }
}
