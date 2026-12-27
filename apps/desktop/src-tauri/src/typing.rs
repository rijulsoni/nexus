//! Types the text that was copied here on the computer whose screen is shown, for programs there
//! into which nothing can be pasted. The page only learns whether it is going on.
use crate::{App, Reply};
use nexus_control::Event;
use std::time::Duration;
use tauri::State;
use tokio::sync::oneshot;

/// In characters. More takes too long, and is better sent as a file.
const MOST: usize = 5_000;
/// Between two characters. Some programs lose them when they come faster.
const PACE: Duration = Duration::from_millis(8);

/// The characters to type, with one line break for each.
fn to_type(text: &str) -> Reply<Vec<char>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let wanted = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
    let letters: Vec<char> = text.chars().filter(wanted).collect();
    match letters.len() {
        0 => Err("no text is copied here".into()),
        1..=MOST => Ok(letters),
        _ => Err("it is longer than 5,000 characters. Send it as a file instead".into()),
    }
}

#[cfg(any(target_os = "macos", windows))]
fn copied() -> Option<String> {
    nexus_platform::clip::read_as_asked()
}
#[cfg(not(any(target_os = "macos", windows)))]
fn copied() -> Option<String> {
    None
}

/// Returns once all of it is typed, or false if someone stopped it.
#[tauri::command]
pub async fn screen_type(app: State<'_, App>) -> Reply<bool> {
    // Off the async threads, because macOS may ask the user first.
    let read = tauri::async_runtime::spawn_blocking(copied);
    let text = read.await.map_err(crate::text)?.unwrap_or_default();
    let letters = to_type(&text)?;
    let (stop, mut stopped) = oneshot::channel();
    // Weak, so that the end of the session is not held up.
    let events = {
        let mut state = app.control.lock().unwrap();
        let input = state.typing(stop)?;
        input.downgrade()
    };
    let mut result = Ok(true);
    for letter in letters {
        // Dropped with the session, or told by `screen_type_stop`.
        if !matches!(stopped.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
            result = Ok(false);
            break;
        }
        let sent = match events.upgrade() {
            Some(events) => events.send(Event::Letter(letter)).await.is_ok(),
            None => false,
        };
        if !sent {
            result = Ok(false);
            break;
        }
        tokio::time::sleep(PACE).await;
    }
    app.control.lock().unwrap().typed(&mut stopped);
    result
}

#[tauri::command]
pub fn screen_type_stop(app: State<'_, App>) {
    app.control.lock().unwrap().stop_typing();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_text_is_typed_and_each_line_ends_once() {
        let all = |text: &str| to_type(text).map(String::from_iter);
        assert_eq!(all("a\r\nb\rc\n\té👋"), Ok("a\nb\nc\n\té👋".into()));
        assert_eq!(all("\u{1b}x\u{8}\u{7f}"), Ok("x".into()));
        assert!(all("").is_err() && all("\u{7}").is_err());
        assert!(all(&"é".repeat(MOST)).is_ok());
        assert!(all(&"é".repeat(MOST + 1)).is_err());
    }
}
