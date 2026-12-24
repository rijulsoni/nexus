//! A page in a window that others cover nearly stands still, and a recording made by it would lose
//! that time.
use objc2::{msg_send, runtime::AnyObject, sel};
use std::ffi::c_void;

/// Lets a page go on at full speed under other windows, or no more. Macs without this ignore it.
///
/// # Safety
/// `view` must be a valid `WKWebView`, and this must be the main thread.
pub unsafe fn draw_while_covered(view: *mut c_void, on: bool) {
    // SAFETY: the caller promises a valid view. The method is asked for before it is used.
    unsafe {
        let Some(view) = view.cast::<AnyObject>().as_ref() else {
            return;
        };
        let known: bool = msg_send![
            view,
            respondsToSelector: sel!(_setWindowOcclusionDetectionEnabled:)
        ];
        if known {
            let _: () = msg_send![view, _setWindowOcclusionDetectionEnabled: !on];
        }
    }
}
