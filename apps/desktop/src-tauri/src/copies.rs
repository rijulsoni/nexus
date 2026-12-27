//! The last texts that were copied here, for whoever turned that on. Only in memory: they are gone
//! when NEXUS ends or this is turned off, and never leave this computer by it.
use crate::{App, Reply};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};
use tauri::State;

const MOST: usize = 20;
/// In bytes. A longer one is most likely no text that someone wants again.
const LONGEST: usize = 256 * 1024;
/// How many characters the page gets to see of each.
const SHOWN: usize = 300;

#[derive(Default)]
pub struct Copies(Mutex<Kept>);
#[derive(Default)]
struct Kept {
    last: u64,
    /// Newest first.
    texts: VecDeque<(u64, String)>,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct Copy {
    id: u64,
    /// How it begins.
    text: String,
    /// There is more of it.
    more: bool,
}

impl Copies {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    pub fn add(&self, text: &str) {
        if text.trim().is_empty() || text.len() > LONGEST {
            return;
        }
        let mut kept = self.kept();
        // Once is enough, at the top.
        kept.texts.retain(|(_, known)| known != text);
        kept.last += 1;
        let id = kept.last;
        kept.texts.push_front((id, text.to_owned()));
        kept.texts.truncate(MOST);
    }
    pub fn clear(&self) {
        self.kept().texts.clear();
    }
    fn all(&self) -> Vec<Copy> {
        let kept = self.kept();
        let shown = |(id, text): &(u64, String)| Copy {
            id: *id,
            text: text.chars().take(SHOWN).collect(),
            more: text.chars().nth(SHOWN).is_some(),
        };
        kept.texts.iter().map(shown).collect()
    }
    fn get(&self, id: u64) -> Option<String> {
        let kept = self.kept();
        let found = kept.texts.iter().find(|(known, _)| *known == id);
        found.map(|(_, text)| text.clone())
    }
}

#[tauri::command]
pub fn copies(app: State<'_, App>) -> Vec<Copy> {
    app.copies.all()
}
#[tauri::command]
pub fn copies_clear(app: State<'_, App>) {
    app.copies.clear();
}
/// Copy it again. It then counts as the newest.
#[tauri::command]
pub async fn copies_use(app: State<'_, App>, id: u64) -> Reply<()> {
    let text = app.copies.get(id).ok_or("It is not kept any more.")?;
    #[cfg(any(target_os = "macos", windows))]
    nexus_platform::clip::write(&text)?;
    app.copies.add(&text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_ones_are_kept_once_each() {
        let copies = Copies::default();
        for number in 0..MOST + 5 {
            copies.add(&format!("text {number}"));
        }
        assert_eq!(copies.all().len(), MOST);
        assert_eq!(copies.all()[0].text, "text 24");
        copies.add("text 10");
        copies.add(" \n");
        copies.add(&"x".repeat(LONGEST + 1));
        let all = copies.all();
        assert_eq!(
            (all.len(), &*all[0].text, &*all[1].text),
            (MOST, "text 10", "text 24")
        );
        assert!(all[2..].iter().all(|copy| copy.text != "text 10"));

        let long = "é".repeat(SHOWN + 1);
        copies.add(&long);
        let first = &copies.all()[0];
        assert!(first.more && first.text.chars().count() == SHOWN);
        assert_eq!(copies.get(first.id), Some(long));
        copies.clear();
        assert!(copies.all().is_empty() && copies.get(first.id).is_none());
    }
}
