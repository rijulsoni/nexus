//! The installed apps, which a phone may open by name and in no other way.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

/// Keeps the list well inside one message.
const MOST: usize = 400;
const MAX_NAME: usize = 80;

#[cfg(target_os = "macos")]
const KIND: &str = "app";
#[cfg(not(target_os = "macos"))]
const KIND: &str = "lnk";

fn folders() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    let (fixed, home, inside) = (
        [
            "/Applications",
            "/System/Applications",
            "/System/Cryptexes/App/System/Applications",
        ]
        .map(PathBuf::from)
        .to_vec(),
        "HOME",
        "Applications",
    );
    #[cfg(not(target_os = "macos"))]
    let (fixed, home, inside) = (
        std::env::var_os("ProgramData")
            .map(|data| PathBuf::from(data).join(r"Microsoft\Windows\Start Menu\Programs"))
            .into_iter()
            .collect::<Vec<_>>(),
        "APPDATA",
        r"Microsoft\Windows\Start Menu\Programs",
    );
    let own = std::env::var_os(home).map(|home| PathBuf::from(home).join(inside));
    fixed.into_iter().chain(own).collect()
}

/// Apps by the name to show. The first folder wins when two hold the same name.
fn find(folders: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    fn look(folder: &Path, deeper: u8, found: &mut BTreeMap<String, PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().is_some_and(|kind| kind == KIND) {
                let name = path.file_stem().and_then(|name| name.to_str());
                let plain = |name: &&str| {
                    name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control)
                };
                if let Some(name) = name.filter(plain) {
                    found.entry(name.to_owned()).or_insert(path);
                }
            } else if deeper > 0 && path.is_dir() {
                look(&path, deeper - 1, found);
            }
        }
    }
    let mut found = BTreeMap::new();
    for folder in folders {
        look(folder, 1, &mut found);
    }
    found
}

pub(crate) fn names() -> Vec<String> {
    let mut names: Vec<_> = find(&folders()).into_keys().collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.truncate(MOST);
    names
}

/// Open an app, or bring it to the front when it is already running.
pub(crate) fn launch(name: &str) -> Result<(), String> {
    let failed = || format!("Couldn’t open {name}.");
    // Looking it up again means that only an installed app can ever be started.
    let path = find(&folders()).remove(name).ok_or_else(failed)?;
    #[cfg(target_os = "macos")]
    let mut open = Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut open = Command::new("explorer");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut open = Command::new("xdg-open");
    let status = open.arg(path).status().map_err(|_| failed())?;
    // Explorer reports failure even when it worked.
    if status.success() || cfg!(target_os = "windows") {
        Ok(())
    } else {
        Err(failed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_apps_and_opens_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let make = |path: &str| {
            std::fs::create_dir_all(root.path().join(format!("{path}.{KIND}"))).unwrap();
        };
        make("one/Chat");
        make("one/Tools/Clock");
        make("one/Tools/Deep/Hidden");
        make("two/Chat");
        std::fs::write(root.path().join("one/notes.txt"), "").unwrap();
        let folders = [root.path().join("one"), root.path().join("two")];
        let found = find(&folders);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["Chat", "Clock"]);
        assert!(found["Chat"].starts_with(&folders[0]));
        for name in ["", "../Chat", "/bin/ls", "Chat.app", "-a Terminal"] {
            assert!(launch(name).is_err(), "{name}");
        }
    }
}
