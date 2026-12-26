//! Shows on top of everything which computer the keyboard and mouse are on. On the computer that
//! is used, an island at the top names who uses it. It opens for a moment when the pointer arrives.
//! On a Mac clicks go through it. On Windows it also opens for a moment when the pointer touches
//! it. On the computer that uses another one, the edge the pointer went over lights up.
//! The window never takes the keyboard. Windows draws no transparent window that lets clicks
//! through, so it covers only the island, or the whole screen while the pointer is elsewhere.
use crate::{
    control::{Over, Place},
    App,
};
use serde::Serialize;
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

const LABEL: &str = "overlay";
const LOOK: Duration = Duration::from_millis(80);
/// Sent again now and then, in case the page was not ready the first time.
const AGAIN: u32 = 12;
const LONGEST_NAME: usize = 32;
/// The island in points: open with room for its glow, and closed with nothing around it.
const OPEN: (f64, f64) = (468., 110.);
const CLOSED: (f64, f64) = (122., 46.);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Shown {
    Island {
        name: String,
        screen: bool,
        only: bool,
        arrivals: u64,
    },
    Away {
        name: String,
        place: Place,
    },
}

pub fn start(handle: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(handle, LABEL, WebviewUrl::App("index.html".into()))
        .title("NEXUS")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()?;
    #[cfg(target_os = "macos")]
    window.set_ignore_cursor_events(true)?;
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let (mut shown, mut ticks) = (None, 0);
        loop {
            tokio::time::sleep(LOOK).await;
            ticks += 1;
            let now = current(&handle);
            if now == shown && ticks % AGAIN != 0 {
                continue;
            }
            let kind = |shown: &Option<Shown>| shown.as_ref().map(std::mem::discriminant);
            if kind(&now) != kind(&shown) {
                match now {
                    // The pointer arrives, and the island opens.
                    Some(Shown::Island { .. }) => fit(&window, true),
                    Some(Shown::Away { .. }) => cover(&window),
                    None => {}
                }
            }
            let _ = handle.emit_to(LABEL, "overlay", &now);
            // At once, so that nothing stays in the way of the pointer.
            let _ = if now.is_some() {
                window.show()
            } else {
                window.hide()
            };
            shown = now;
        }
    });
    Ok(())
}

/// Makes room for the island, open or closed.
#[tauri::command]
pub fn overlay_fit(handle: AppHandle, open: bool) {
    if let Some(window) = handle.get_webview_window(LABEL) {
        fit(&window, open);
    }
}

fn current(handle: &AppHandle) -> Option<Shown> {
    let app = handle.state::<App>();
    let over = app.control.lock().unwrap().over()?;
    let names = app.names.lock().unwrap();
    let name = |peer: &String| clean(names.get(peer).map_or("", |name| name));
    Some(match over {
        Over::Hosted {
            peer,
            screen,
            only,
            arrivals,
        } => Shown::Island {
            name: name(&peer),
            screen,
            only,
            arrivals,
        },
        Over::Away { peer, place } => Shown::Away {
            name: name(&peer),
            place,
        },
    })
}

fn clean(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_NAME)
        .collect();
    match name.trim() {
        "" => "Another computer".into(),
        name => name.into(),
    }
}

/// The main display, one pixel short so that Windows does not take it for a full-screen program.
fn cover(window: &WebviewWindow) {
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let (at, size) = (monitor.position(), monitor.size());
        let _ = window.set_size(PhysicalSize::new(size.width, size.height.saturating_sub(1)));
        let _ = window.set_position(PhysicalPosition::new(at.x, at.y));
    }
}

/// At the top of the main display, in the middle.
fn fit(window: &WebviewWindow, open: bool) {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let (width, height) = if open { OPEN } else { CLOSED };
    let scale = monitor.scale_factor();
    let (width, height) = (
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    );
    let (at, size) = (monitor.position(), monitor.size());
    let left = at.x + (size.width.saturating_sub(width) / 2) as i32;
    let _ = window.set_size(PhysicalSize::new(width, height));
    let _ = window.set_position(PhysicalPosition::new(left, at.y));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_and_never_empty() {
        assert_eq!(clean(" \u{7}\n"), "Another computer");
        assert_eq!(clean("Studio\n"), "Studio");
        assert_eq!(clean(&"x".repeat(500)).len(), LONGEST_NAME);
    }
}
