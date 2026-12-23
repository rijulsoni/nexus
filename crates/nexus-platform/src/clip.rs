//! Copied text and pictures on this computer. Pictures are PNG here. Reading it is held back on macOS until the user has chosen
//! to allow it always, because macOS would otherwise ask again after every copy.

use std::sync::{Mutex, MutexGuard};

/// The largest picture, in pixels. Little data can unpack to far more than fits in memory.
const MOST_PIXELS: u64 = 50_000_000;

/// The clipboard's version after `write_picture`. Held while that writes.
static OURS: Mutex<Option<u64>> = Mutex::new(None);
fn ours() -> MutexGuard<'static, Option<u64>> {
    OURS.lock().unwrap_or_else(|error| error.into_inner())
}

/// Counts changes of the clipboard. Never seen in the middle of `write_picture`.
pub fn version() -> u64 {
    let _whole = ours();
    system::version()
}
/// Whether that version is a picture that `write_picture` put there. Systems convert pictures,
/// so it cannot be recognized by its contents.
pub fn is_ours(version: u64) -> bool {
    *ours() == Some(version)
}
pub fn read_picture() -> Option<Vec<u8>> {
    system::read_picture().filter(|png| fits(png))
}
pub fn write_picture(png: &[u8]) -> Result<(), String> {
    if !fits(png) {
        return Err("this is no picture, or too large".into());
    }
    let mut ours = ours();
    let written = system::write_picture(png);
    // Also after a failure, which can leave a part of it.
    *ours = Some(system::version());
    written
}
/// Whether it begins like a PNG of a size that can be unpacked.
fn fits(png: &[u8]) -> bool {
    let Some((b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", rest)) = png.split_at_checked(16) else {
        return false;
    };
    let side = |at: usize| {
        let bytes = rest.get(at..at + 4)?.try_into().ok()?;
        Some(u64::from(u32::from_be_bytes(bytes)))
    };
    let pixels = side(0).zip(side(4)).map(|(width, height)| width * height);
    pixels.is_some_and(|pixels| (1..=MOST_PIXELS).contains(&pixels))
}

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
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardAccessBehavior,
        NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
    };
    use objc2_foundation::{ns_string, NSData, NSDictionary, NSString};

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

    pub fn read_picture() -> Option<Vec<u8>> {
        autoreleasepool(|_| picture_from(&NSPasteboard::generalPasteboard()))
    }

    pub fn write_picture(png: &[u8]) -> Result<(), String> {
        autoreleasepool(|_| picture_to(&NSPasteboard::generalPasteboard(), png))
    }

    /// Whether something there is not meant for programs that watch.
    fn is_private(board: &NSPasteboard) -> bool {
        let Some(kinds) = board.types() else {
            return false;
        };
        // Set by password managers, and by macOS for what was copied on an iPhone, which
        // would first have to be fetched from there.
        let private = [
            ns_string!("org.nspasteboard.ConcealedType"),
            ns_string!("org.nspasteboard.TransientType"),
            ns_string!("com.apple.is-remote-clipboard"),
        ];
        private.iter().any(|kind| kinds.containsObject(kind))
    }

    pub(super) fn picture_from(board: &NSPasteboard) -> Option<Vec<u8>> {
        if is_private(board) {
            return None;
        }
        // SAFETY: constant strings that AppKit sets before any of our code runs.
        let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
        if let Some(data) = board.dataForType(png) {
            return Some(data.to_vec());
        }
        let picture = NSBitmapImageRep::imageRepWithData(&*board.dataForType(tiff)?)?;
        // SAFETY: no properties are given, so none has a wrong type.
        let data = unsafe {
            picture.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        };
        Some(data?.to_vec())
    }

    pub(super) fn picture_to(board: &NSPasteboard, png: &[u8]) -> Result<(), String> {
        let data = NSData::with_bytes(png);
        // Some programs only take TIFF. This also finds out whether it is a picture at all.
        let tiff = NSBitmapImageRep::imageRepWithData(&data)
            .and_then(|picture| picture.TIFFRepresentation())
            .ok_or("macOS cannot read this picture")?;
        board.clearContents();
        // SAFETY: as above.
        let kinds = unsafe { [NSPasteboardTypePNG, NSPasteboardTypeTIFF] };
        if board.setData_forType(Some(&data), kinds[0])
            && board.setData_forType(Some(&tiff), kinds[1])
        {
            Ok(())
        } else {
            Err("macOS did not take the copied picture".into())
        }
    }

    pub(super) fn read_from(board: &NSPasteboard) -> Option<String> {
        if is_private(board) {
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
    use image::{ExtendedColorType, ImageEncoder, ImageFormat};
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

    /// Whether something there is not meant for programs that watch.
    fn is_private() -> bool {
        // Set by password managers to keep a copy away from programs that watch.
        let private = [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("Clipboard Viewer Ignore"),
        ];
        // SAFETY: constant strings that end in zero. A failed registration gives 0, which is
        // never available.
        private
            .iter()
            .any(|name| unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(*name)) } != 0)
    }

    pub fn read_picture() -> Option<Vec<u8>> {
        if is_private() {
            return None;
        }
        let picture = arboard::Clipboard::new().ok()?.get_image().ok()?;
        let (width, height) = (picture.width as u32, picture.height as u32);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&picture.bytes, width, height, ExtendedColorType::Rgba8)
            .ok()?;
        Some(png)
    }

    pub fn write_picture(png: &[u8]) -> Result<(), String> {
        let picture = image::load_from_memory_with_format(png, ImageFormat::Png)
            .map_err(|error| error.to_string())?
            .into_rgba8();
        let picture = arboard::ImageData {
            width: picture.width() as usize,
            height: picture.height() as usize,
            bytes: picture.into_raw().into(),
        };
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_image(picture))
            .map_err(|error| error.to_string())
    }

    pub fn read() -> Option<String> {
        if is_private() {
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

pub use system::{access, read, write};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    //! On a clipboard of their own. The real one is neither read nor changed.
    use super::{
        fits,
        system::{picture_from, picture_to, read_from, write_to},
    };
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeTIFF};
    use objc2_foundation::{ns_string, NSArray};

    /// Two pixels, red and half transparent green.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 244, 34, 127, 138, 0, 0, 0, 15, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 8, 27, 0, 16, 121, 3, 126, 125, 99, 206, 215, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
        130,
    ];

    #[test]
    fn pictures_survive_and_secrets_stay() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert_eq!(picture_from(&board), None);
        picture_to(&board, PNG).unwrap();
        assert_eq!(picture_from(&board).as_deref(), Some(PNG));
        assert_eq!(read_from(&board), None);
        // SAFETY: a constant string that AppKit sets before any of our code runs.
        let kind = unsafe { NSPasteboardTypeTIFF };
        let tiff = board.dataForType(kind).unwrap();
        // Many programs only give TIFF.
        board.clearContents();
        assert!(board.setData_forType(Some(&tiff), kind));
        assert!(fits(&picture_from(&board).unwrap()));

        // SAFETY: no owner is given.
        let private = ns_string!("org.nspasteboard.ConcealedType");
        unsafe { board.addTypes_owner(&NSArray::from_slice(&[private]), None) };
        assert_eq!(picture_from(&board), None);
        // What is no picture leaves the clipboard as it was.
        write_to(&board, "still here").unwrap();
        assert!(picture_to(&board, b"nonsense").is_err());
        assert_eq!(read_from(&board).as_deref(), Some("still here"));
        // SAFETY: ours alone, and not used afterwards.
        let () = unsafe { objc2::msg_send![&*board, releaseGlobally] };
    }

    #[test]
    fn only_pictures_of_a_sane_size_fit() {
        assert!(fits(PNG));
        let sized = |width: u32, height: u32| {
            let sides = [width.to_be_bytes(), height.to_be_bytes()].concat();
            [&PNG[..16], &sides, &PNG[24..]].concat()
        };
        assert!(fits(&sized(7680, 4320)));
        for bad in [
            sized(0, 5),
            sized(100_000, 100_000),
            sized(u32::MAX, u32::MAX),
        ] {
            assert!(!fits(&bad));
        }
        assert!(!fits(&PNG[..20]) && !fits(b"") && !fits(&[0; 100]));
    }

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
