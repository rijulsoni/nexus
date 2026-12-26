//! The icon in the menu bar, or next to the clock on Windows. It says who is using what, and
//! stops it without the window.
use crate::{control, show, App};
use std::time::Duration;
use tauri::{
    image::Image,
    menu::{MenuBuilder, MenuItemBuilder},
    tray::{TrayIcon, TrayIconBuilder},
    AppHandle, Manager,
};

const ID: &str = "nexus";
const LOOK: Duration = Duration::from_millis(500);
const LONGEST_NAME: usize = 32;

/// Something in use now, and how to end it.
#[derive(Clone, Debug, PartialEq)]
struct Use {
    text: String,
    stop: &'static str,
    id: &'static str,
}

/// What is in use, by the names people gave. `hosted` also says whether it only watches, and
/// `outgoing` whether the pointer is there.
fn uses(
    hosted: Option<(&str, bool)>,
    outgoing: Option<(&str, bool)>,
    phone: Option<&str>,
) -> Vec<Use> {
    let mut uses = Vec::new();
    if let Some((name, only)) = hosted {
        let does = if only { "sees" } else { "is controlling" };
        uses.push(Use {
            text: format!("{} {does} this computer", clean(name)),
            stop: "Stop",
            id: "stop-hosted",
        });
    }
    if let Some((name, driving)) = outgoing {
        let name = clean(name);
        uses.push(Use {
            text: if driving {
                format!("You are using {name}")
            } else {
                format!("{name} is ready at the edge")
            },
            stop: "End",
            id: "stop-outgoing",
        });
    }
    if let Some(name) = phone {
        uses.push(Use {
            text: format!("{} is controlling this computer", clean(name)),
            stop: "Stop phone",
            id: "stop-phone",
        });
    }
    uses
}

/// A phone names itself, so its name may hold anything. Menus also turn a single & into an
/// underline.
fn clean(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_NAME)
        .collect();
    match name.trim() {
        "" => "An unnamed device".into(),
        name => name.replace('&', "&&"),
    }
}

/// Two screens, one in front of the other. Outlined while nothing is in use, and full otherwise.
fn picture(full: bool) -> Image<'static> {
    const SIZE: i32 = 36;
    const LINE: i32 = 3;
    const BACK: [i32; 4] = [2, 6, 24, 21];
    const FRONT: [i32; 4] = [14, 15, 34, 30];
    // macOS colours the shape itself. Green shows on a light and on a dark taskbar.
    let colour = if cfg!(target_os = "macos") {
        [0, 0, 0]
    } else {
        [0x1F, 0xB5, 0x8F]
    };
    let within = |[left, top, right, bottom]: [i32; 4], by: i32, x: i32, y: i32| {
        let (dx, dy) = (
            (x - left - by).min(right - 1 - by - x),
            (y - top - by).min(bottom - 1 - by - y),
        );
        // Without the outermost pixel of each corner.
        dx >= 0 && dy >= 0 && dx + dy > 0
    };
    let drawn = |area, x, y| within(area, 0, x, y) && (full || !within(area, LINE, x, y));
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let gap = within(FRONT, -2, x, y);
            let on = drawn(FRONT, x, y) || (!gap && drawn(BACK, x, y));
            pixels.extend(colour);
            pixels.push(if on { 255 } else { 0 });
        }
    }
    Image::new_owned(pixels, SIZE as u32, SIZE as u32)
}

/// Whether closing the window may leave NEXUS running, because it can still be reached.
pub fn is_there(handle: &AppHandle) -> bool {
    handle.tray_by_id(ID).is_some()
}

pub fn start(handle: &AppHandle) -> tauri::Result<()> {
    let tray = TrayIconBuilder::with_id(ID)
        .icon_templated(picture(false))
        .show_menu_on_left_click(true)
        .on_menu_event(|handle, event| chosen(handle, event.id().as_ref()))
        .build(handle)?;
    refresh(handle, &tray, &[])?;
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let mut shown = Vec::new();
        loop {
            tokio::time::sleep(LOOK).await;
            let now = current(&handle).await;
            // Only on a change, because it closes a menu that is open.
            if now != shown && refresh(&handle, &tray, &now).is_ok() {
                shown = now;
            }
        }
    });
    Ok(())
}

async fn current(handle: &AppHandle) -> Vec<Use> {
    let app = handle.state::<App>();
    let phone = app
        .phone
        .lock()
        .await
        .as_ref()
        .and_then(|remote| remote.phone());
    let (hosted, outgoing, only) = {
        let state = app.control.lock().unwrap();
        let (hosted, outgoing) = state.in_use();
        (hosted, outgoing, state.only_watched())
    };
    let names = app.names.lock().unwrap();
    let name = |peer: &String| names.get(peer).cloned().unwrap_or_default();
    let (hosted, outgoing) = (
        hosted.as_ref().map(name),
        outgoing
            .as_ref()
            .map(|(peer, driving)| (name(peer), *driving)),
    );
    uses(
        hosted.as_deref().map(|name| (name, only)),
        outgoing.as_ref().map(|(name, driving)| (&**name, *driving)),
        phone.as_deref(),
    )
}

fn refresh(handle: &AppHandle, tray: &TrayIcon, uses: &[Use]) -> tauri::Result<()> {
    let line = |text: &str| MenuItemBuilder::new(text).enabled(false).build(handle);
    let mut menu = MenuBuilder::new(handle);
    if uses.is_empty() {
        menu = menu.item(&line("Nothing is being shared")?);
    }
    for one in uses {
        menu = menu.item(&line(&one.text)?).text(one.id, one.stop);
    }
    let menu = menu
        .separator()
        .text("open", "Open NEXUS")
        .text("quit", "Quit NEXUS")
        .build()?;
    tray.set_menu(Some(menu))?;
    tray.set_icon_templated(Some(picture(!uses.is_empty())))?;
    let tip = uses.first().map_or("NEXUS", |one| &one.text);
    tray.set_tooltip(Some(tip.replace("&&", "&")))
}

fn chosen(handle: &AppHandle, id: &str) {
    match id {
        "stop-hosted" => control::control_stop(handle.state()),
        "stop-outgoing" => control::control_leave(handle.state()),
        "stop-phone" => {
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                *handle.state::<App>().phone.lock().await = None;
            });
        }
        "open" => show(handle),
        "quit" => handle.exit(0),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_in_use_is_named_and_can_be_stopped() {
        assert!(uses(None, None, None).is_empty());
        let all = uses(Some(("Studio", false)), None, Some("Tom & Ann\u{7}\n"));
        let shown: Vec<_> = all.iter().map(|one| (&*one.text, one.id)).collect();
        assert_eq!(
            shown,
            [
                ("Studio is controlling this computer", "stop-hosted"),
                ("Tom && Ann is controlling this computer", "stop-phone"),
            ]
        );
        let watched = uses(Some(("Studio", true)), None, None);
        assert_eq!(watched[0].text, "Studio sees this computer");
        let text = |driving| uses(None, Some(("Studio", driving)), None)[0].text.clone();
        assert_eq!(text(true), "You are using Studio");
        assert_eq!(text(false), "Studio is ready at the edge");
        assert_eq!(clean(" \n"), "An unnamed device");
        assert_eq!(clean(&"x".repeat(500)).len(), LONGEST_NAME);
    }

    #[test]
    fn the_picture_shows_whether_something_is_in_use() {
        let ink = |full| {
            let picture = picture(full);
            assert_eq!(picture.rgba().len(), 36 * 36 * 4);
            // For looking at it: NEXUS_PICTURE=/folder cargo test picture
            if let Ok(folder) = std::env::var("NEXUS_PICTURE") {
                std::fs::write(format!("{folder}/tray-{full}.rgba"), picture.rgba()).unwrap();
            }
            picture.rgba().chunks(4).filter(|dot| dot[3] > 0).count()
        };
        assert!(ink(true) > ink(false) && ink(false) > 0);
    }
}
