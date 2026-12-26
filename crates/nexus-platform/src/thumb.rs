//! A small picture of what is in a file, made by the system: of photos, and of whatever else it
//! knows, such as PDF or video.
use std::path::Path;

/// Four bytes for each pixel: red, green, blue and 255.
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
/// The longest side, in pixels.
pub const LONGEST: u32 = 512;

#[cfg(target_os = "macos")]
pub use mac::thumb;
#[cfg(windows)]
pub use win::thumb;

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use block2::RcBlock;
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject, Encoding, RefEncode};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSString, NSURL};
    use std::{ffi::c_void, sync::mpsc, time::Duration};

    #[link(name = "QuickLookThumbnailing", kind = "framework")]
    unsafe extern "C" {}
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageGetWidth(image: *const c_void) -> usize;
        fn CGImageGetHeight(image: *const c_void) -> usize;
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits: usize,
            row: usize,
            space: *mut c_void,
            info: u32,
        ) -> *mut c_void;
        fn CGContextSetRGBFillColor(context: *mut c_void, r: f64, g: f64, b: f64, a: f64);
        fn CGContextFillRect(context: *mut c_void, area: CGRect);
        fn CGContextDrawImage(context: *mut c_void, area: CGRect, image: *const c_void);
        fn CGContextRelease(context: *mut c_void);
    }
    #[repr(C)]
    struct Image([u8; 0]);
    // SAFETY: this is how macOS names what `CGImageRef` points to.
    unsafe impl RefEncode for Image {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
    }
    /// kCGImageAlphaPremultipliedLast, which is red, green, blue and then how solid it is.
    const RGBA: u32 = 1;
    /// QLThumbnailGenerationRequestRepresentationTypeThumbnail: not the icon of the program.
    const THUMBNAIL: usize = 1 << 2;
    const PATIENCE: Duration = Duration::from_secs(12);

    pub fn thumb(path: &Path) -> Option<Thumb> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let (tell, told) = mpsc::channel();
        let done = RcBlock::new(move |found: *mut AnyObject, _: *mut AnyObject| {
            // SAFETY: macOS passes a valid object or null, and it lives until this returns.
            let picture = unsafe { found.as_ref() }.and_then(|found| {
                let image: *const Image = unsafe { msg_send![found, CGImage] };
                draw(image.cast())
            });
            let _ = tell.send(picture);
        });
        let side = f64::from(LONGEST);
        let size = CGSize {
            width: side,
            height: side,
        };
        // SAFETY: the classes are in the framework above since macOS 10.15, the arguments have the
        // types that they are declared with, and macOS keeps the block for as long as it needs it.
        unsafe {
            let request: *mut AnyObject = msg_send![class!(QLThumbnailGenerationRequest), alloc];
            let request: *mut AnyObject = msg_send![request, initWithFileAtURL: &*url, size: size, scale: 1f64, representationTypes: THUMBNAIL];
            let request = Retained::from_raw(request)?;
            let maker: *mut AnyObject = msg_send![class!(QLThumbnailGenerator), sharedGenerator];
            let _: () = msg_send![maker, generateBestRepresentationForRequest: &*request, completionHandler: &*done];
        }
        told.recv_timeout(PATIENCE).ok()?
    }

    fn draw(image: *const c_void) -> Option<Thumb> {
        if image.is_null() {
            return None;
        }
        // SAFETY: the image is valid, `pixels` has room for all rows and outlives the context, and
        // what is created here is released once.
        unsafe {
            let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
            let most = 2 * LONGEST as usize;
            if !(1..=most).contains(&width) || !(1..=most).contains(&height) {
                return None;
            }
            let mut pixels = vec![0u8; width * height * 4];
            let space = CGColorSpaceCreateDeviceRGB();
            let data = pixels.as_mut_ptr().cast();
            let context = CGBitmapContextCreate(data, width, height, 8, width * 4, space, RGBA);
            CGColorSpaceRelease(space);
            if context.is_null() {
                return None;
            }
            let all = CGRect {
                origin: CGPoint { x: 0., y: 0. },
                size: CGSize {
                    width: width as f64,
                    height: height as f64,
                },
            };
            // Paper, for pictures that one can see through.
            CGContextSetRGBFillColor(context, 1., 1., 1., 1.);
            CGContextFillRect(context, all);
            CGContextDrawImage(context, all, image);
            CGContextRelease(context);
            Some(Thumb {
                width: width as u32,
                height: height as u32,
                pixels,
            })
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::SIZE,
            Graphics::Gdi::{
                DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
                BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
            },
            System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
            },
        },
    };

    pub fn thumb(path: &Path) -> Option<Thumb> {
        let path = path.to_owned();
        // A thread of its own, because parts of Windows that make the picture choose how it runs.
        std::thread::spawn(move || {
            // SAFETY: undone once below, on the same thread.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()? };
            let found = make(&path);
            unsafe { CoUninitialize() };
            found
        })
        .join()
        .ok()?
    }

    fn make(path: &Path) -> Option<Thumb> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let side = LONGEST as i32;
        // SAFETY: the name ends with a zero and outlives the call, and the bitmap is ours.
        unsafe {
            let item: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).ok()?;
            let size = SIZE { cx: side, cy: side };
            let bitmap = item.GetImage(size, SIIGBF_THUMBNAILONLY).ok()?;
            let found = read(bitmap);
            let _ = DeleteObject(bitmap.into());
            found
        }
    }

    /// # Safety
    /// The bitmap must be valid.
    unsafe fn read(bitmap: HBITMAP) -> Option<Thumb> {
        let mut about = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        // SAFETY: there is room for what is written, here and below.
        if unsafe { GetObjectW(bitmap.into(), size, Some((&raw mut about).cast())) } == 0 {
            return None;
        }
        let (width, height) = (about.bmWidth, about.bmHeight.abs());
        let most = 2 * LONGEST as i32;
        if !(1..=most).contains(&width) || !(1..=most).contains(&height) {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // From the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let rows = unsafe {
            let screen = GetDC(None);
            let rows = GetDIBits(
                screen,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            rows
        };
        if rows != height {
            return None;
        }
        super::on_paper(&mut pixels);
        Some(Thumb {
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }
}

/// From blue, green, red and how solid it is, with that already applied. Many pictures leave the
/// last one at zero everywhere, and are solid.
#[cfg(any(windows, test))]
fn on_paper(pixels: &mut [u8]) {
    let solid = pixels.as_chunks::<4>().0.iter().all(|dot| dot[3] == 0);
    for dot in pixels.as_chunks_mut::<4>().0 {
        let paper = if solid { 0 } else { 255 - dot[3] };
        let [b, g, r] = [dot[0], dot[1], dot[2]].map(|part| part.saturating_add(paper));
        dot.copy_from_slice(&[r, g, b, 255]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_put_in_order_and_on_paper() {
        let mut solid = [1, 2, 3, 0, 4, 5, 6, 0];
        on_paper(&mut solid);
        assert_eq!(solid, [3, 2, 1, 255, 6, 5, 4, 255]);
        let mut glass = [0, 0, 100, 100, 0, 0, 0, 0];
        on_paper(&mut glass);
        assert_eq!(glass, [255, 155, 155, 255, 255, 255, 255, 255]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_picture_becomes_small_and_text_without_end_does_not() {
        let icon = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/desktop/src-tauri/icons/128x128@2x.png");
        let found = thumb(&icon.canonicalize().unwrap()).expect("a thumbnail");
        assert!(found.width.max(found.height) <= 2 * LONGEST);
        assert_eq!(
            found.pixels.len(),
            (found.width * found.height * 4) as usize
        );
        assert!(found.pixels.chunks(4).all(|dot| dot[3] == 255));
        assert!(found.pixels.chunks(4).any(|dot| dot[..3] != [255; 3]));
        assert!(thumb(Path::new("/nowhere/x.png")).is_none());
    }
}
