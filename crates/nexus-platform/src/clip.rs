//! Copied text on this computer. Reading it is held back on macOS until the user has chosen
//! to allow it always, because macOS would otherwise ask again after every copy.

/// Whether programs may read what other programs copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipAccess {
    Allowed,
    /// macOS has not asked about this program yet. The first read makes it ask.
    Untried,
    /// macOS would ask every time.
    Asks,
    Denied,
}

#[cfg(target_os = "macos")]
mod system {
    use super::ClipAccess;
    use objc2::{rc::autoreleasepool, runtime::NSObjectProtocol, sel};
    use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardTypeString};
    use objc2_foundation::{ns_string, NSString};

    pub fn access() -> ClipAccess {
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            // Before macOS 15.4 there is nothing to allow.
            if !board.respondsToSelector(sel!(accessBehavior)) {
                return ClipAccess::Allowed;
            }
            match board.accessBehavior() {
                NSPasteboardAccessBehavior::AlwaysAllow => ClipAccess::Allowed,
                NSPasteboardAccessBehavior::Default => ClipAccess::Untried,
                NSPasteboardAccessBehavior::AlwaysDeny => ClipAccess::Denied,
                _ => ClipAccess::Asks,
            }
        })
    }

    pub fn version() -> u64 {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u64)
    }

    pub fn read() -> Option<String> {
        autoreleasepool(|_| read_from(&NSPasteboard::generalPasteboard()))
    }

    pub fn write(text: &str) -> Result<(), String> {
        autoreleasepool(|_| write_to(&NSPasteboard::generalPasteboard(), text))
    }

    pub(super) fn read_from(board: &NSPasteboard) -> Option<String> {
        let kinds = board.types()?;
        // Set by password managers, and by macOS for what was copied on an iPhone, which
        // would first have to be fetched from there.
        let private = [
            ns_string!("org.nspasteboard.ConcealedType"),
            ns_string!("org.nspasteboard.TransientType"),
            ns_string!("com.apple.is-remote-clipboard"),
        ];
        if private.iter().any(|kind| kinds.containsObject(kind)) {
            return None;
        }
        // SAFETY: a constant string that AppKit sets before any of our code runs.
        let text = board.stringForType(unsafe { NSPasteboardTypeString })?;
        Some(text.to_string())
    }

    pub(super) fn write_to(board: &NSPasteboard, text: &str) -> Result<(), String> {
        board.clearContents();
        // SAFETY: as above.
        let kind = unsafe { NSPasteboardTypeString };
        if board.setString_forType(&NSString::from_str(text), kind) {
            Ok(())
        } else {
            Err("macOS did not take the copied text".into())
        }
    }
}

#[cfg(windows)]
mod system {
    use super::ClipAccess;
    use windows_sys::{
        w,
        Win32::System::DataExchange::{
            GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
        },
    };

    pub fn access() -> ClipAccess {
        ClipAccess::Allowed
    }

    pub fn version() -> u64 {
        // SAFETY: takes no arguments.
        unsafe { GetClipboardSequenceNumber() }.into()
    }

    pub fn read() -> Option<String> {
        // Set by password managers to keep a copy away from programs that watch.
        let private = [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("Clipboard Viewer Ignore"),
        ];
        // SAFETY: constant strings that end in zero. A failed registration gives 0, which is
        // never available.
        let hidden = private.iter().any(
            |name| unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(*name)) } != 0,
        );
        if hidden {
            return None;
        }
        arboard::Clipboard::new().ok()?.get_text().ok()
    }

    pub fn write(text: &str) -> Result<(), String> {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(text))
            .map_err(|error| error.to_string())
    }
}

pub use system::{access, read, version, write};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    //! On a clipboard of their own. The real one is neither read nor changed.
    use super::system::{read_from, write_to};
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{ns_string, NSArray};

    #[test]
    fn text_survives_and_secrets_stay() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert_eq!(read_from(&board), None);
        for text in ["नमक 👋\nline two", ""] {
            write_to(&board, text).unwrap();
            assert_eq!(read_from(&board).as_deref(), Some(text));
        }
        for private in [
            ns_string!("org.nspasteboard.ConcealedType"),
            ns_string!("org.nspasteboard.TransientType"),
        ] {
            write_to(&board, "secret").unwrap();
            // SAFETY: no owner is given.
            unsafe { board.addTypes_owner(&NSArray::from_slice(&[private]), None) };
            assert_eq!(read_from(&board), None);
        }
        write_to(&board, "plain again").unwrap();
        assert!(read_from(&board).is_some());
        // SAFETY: ours alone, and not used afterwards.
        let () = unsafe { objc2::msg_send![&*board, releaseGlobally] };
    }
}
