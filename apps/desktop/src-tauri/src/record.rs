//! Pictures and recordings of another computer's screen. The page makes them, because it has the
//! pictures; here they become new files in Downloads.
use crate::{text, App, Reply};
use nexus_core::files::fresh_file;
use std::{fs::File, io::Write, path::PathBuf, sync::Mutex};
use tauri::{
    ipc::{InvokeBody, Request},
    AppHandle, Manager, State,
};

#[derive(Default)]
pub struct Record {
    /// Written as it goes, so that what is there survives a crash.
    recording: Mutex<Option<(File, PathBuf)>>,
    last: Mutex<Option<PathBuf>>,
}

fn new_file(handle: &AppHandle, name: &str) -> Reply<(File, PathBuf)> {
    let folder = handle.path().download_dir().map_err(text)?;
    fresh_file(&folder, name).map_err(text)
}
/// On a Mac, a covered page would lose most of the time it records.
fn keep_drawing(window: &tauri::WebviewWindow, on: bool) {
    #[cfg(target_os = "macos")]
    let _ = window.with_webview(move |view| {
        // SAFETY: Tauri gives its WKWebView, on the main thread.
        unsafe { nexus_platform::draw_while_covered(view.inner(), on) };
    });
    #[cfg(not(target_os = "macos"))]
    let _ = (window, on);
}
fn bytes<'a>(request: &'a Request<'_>) -> Reply<&'a [u8]> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes),
        InvokeBody::Json(_) => Err("this is not a file".into()),
    }
}

/// Keep a picture. Its name comes in a header, because the picture is all of the body.
#[tauri::command]
pub async fn screenshot_save(
    handle: AppHandle,
    app: State<'_, App>,
    request: Request<'_>,
) -> Reply<()> {
    let picture = bytes(&request)?;
    let name = request.headers().get("name").and_then(|n| n.to_str().ok());
    let (mut file, path) = new_file(&handle, name.unwrap_or("NEXUS.png"))?;
    if let Err(error) = file.write_all(picture) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(text(error));
    }
    *app.record.last.lock().unwrap() = Some(path);
    Ok(())
}

#[tauri::command]
pub async fn recording_start(
    handle: AppHandle,
    window: tauri::WebviewWindow,
    app: State<'_, App>,
    name: String,
) -> Reply<()> {
    let new = new_file(&handle, &name)?;
    keep_drawing(&window, true);
    *app.record.recording.lock().unwrap() = Some(new);
    Ok(())
}

#[tauri::command]
pub async fn recording_add(app: State<'_, App>, request: Request<'_>) -> Reply<()> {
    let mut recording = app.record.recording.lock().unwrap();
    let (file, _) = recording.as_mut().ok_or("no recording is on")?;
    file.write_all(bytes(&request)?).map_err(text)
}

/// Close the recording. One without anything in it is not kept.
#[tauri::command]
pub async fn recording_end(window: tauri::WebviewWindow, app: State<'_, App>) -> Reply<()> {
    keep_drawing(&window, false);
    let recording = app.record.recording.lock().unwrap().take();
    let (file, path) = recording.ok_or("no recording is on")?;
    let empty = file.metadata().is_ok_and(|about| about.len() == 0);
    drop(file);
    if empty {
        let _ = std::fs::remove_file(path);
        return Err("nothing was recorded".into());
    }
    *app.record.last.lock().unwrap() = Some(path);
    Ok(())
}

/// Show the last picture or recording in its folder.
#[tauri::command]
pub fn record_show(app: State<'_, App>) -> Reply<()> {
    let path = app.record.last.lock().unwrap().clone();
    crate::show_file(&path.ok_or("Nothing was saved yet.")?)
}
