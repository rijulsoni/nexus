//! Tidying up folders for another computer: new folders, new names, and a glimpse of a text. What
//! exists is never replaced.
use crate::files::safe_name;
use std::{
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

/// How much of a text is shown, in bytes.
pub const GLIMPSE: usize = 32 * 1024;

type Said<T> = Result<T, String>;
fn text(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "that computer does not let NEXUS change this".into(),
        io::ErrorKind::NotFound => "it is not there any more".into(),
        _ => error.to_string(),
    }
}

/// A path on a disk of this computer. A path on Windows can also name another computer, which
/// would then be told who the user here is.
pub fn on_a_disk(path: &str) -> Said<PathBuf> {
    let path = PathBuf::from(path);
    let here = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), std::path::Prefix::Disk(_))
        }
        first => cfg!(not(windows)) && first == Some(Component::RootDir),
    };
    if here && path.is_absolute() {
        Ok(path)
    } else {
        Err("there is no such folder".into())
    }
}

/// What the system does not show in a folder either.
#[cfg(windows)]
pub fn hidden(_: &str, about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    about.file_attributes() & HIDDEN != 0
}
/// What the system does not show in a folder either.
#[cfg(not(windows))]
pub fn hidden(name: &str, _: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

/// A name that both systems can have, and that is no way out of the folder.
fn good(name: &str) -> Said<&str> {
    let name = name.trim();
    if !name.is_empty() && safe_name(name) == name {
        Ok(name)
    } else {
        Err("this cannot be a name. Leave out / \\ : * ? \" < > | and a dot at either end".into())
    }
}
fn is_there(path: &Path) -> bool {
    // Of a link itself, also of one that leads nowhere.
    fs::symlink_metadata(path).is_ok()
}

/// Whether this may be renamed or put away: not a disk, nor one of the folders that everything
/// else is in.
pub fn may_change(path: &Path, kept: &[PathBuf]) -> Said<()> {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    // Not the last part, which may be a link that is meant itself.
    let within = path.parent().map(real);
    let (Some(within), Some(name)) = (within, path.file_name()) else {
        return Err("this folder has to stay as it is".into());
    };
    let whole = within.join(name);
    if kept.iter().any(|kept| real(kept).starts_with(&whole)) {
        return Err("this folder has to stay as it is".into());
    }
    if !is_there(&whole) {
        return Err("it is not there any more".into());
    }
    Ok(())
}

pub fn new_folder(within: &Path, name: &str) -> Said<()> {
    let folder = within.join(good(name)?);
    if is_there(&folder) {
        return Err("there is something with that name already".into());
    }
    fs::create_dir(folder).map_err(text)
}

pub fn rename(path: &Path, name: &str) -> Said<()> {
    let name = good(name)?;
    let to = path.with_file_name(name);
    let before = path.file_name().unwrap_or_default().to_string_lossy();
    // Only small and capital letters differ, and then it may be the same file.
    let same = before.to_lowercase() == name.to_lowercase();
    if is_there(&to) && !(same && is_one(path, &to)) {
        return Err("there is something with that name already".into());
    }
    fs::rename(path, to).map_err(text)
}
/// Whether two names lead to one file.
fn is_one(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// How a text begins. Nothing if it does not look like one.
pub fn glimpse(path: &Path) -> Option<String> {
    let about = fs::metadata(path).ok()?;
    // Reading from a pipe or a device could wait forever.
    if !about.is_file() || about.len() == 0 {
        return None;
    }
    let mut begin = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(GLIMPSE as u64).read_to_end(&mut begin).ok()?;
    let good = match std::str::from_utf8(&begin) {
        Ok(text) => text,
        // It may have been cut within a letter.
        Err(error) if begin.len() == GLIMPSE && begin.len() - error.valid_up_to() < 4 => {
            std::str::from_utf8(&begin[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
    (!good.contains(odd)).then(|| good.trim_start_matches('\u{feff}').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_change_and_nothing_is_replaced() {
        let folder = std::env::temp_dir().join(format!("nexus-change-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        new_folder(&folder, " Bills ").unwrap();
        assert!(folder.join("Bills").is_dir());
        assert!(new_folder(&folder, "Bills")
            .unwrap_err()
            .contains("already"));
        for bad in ["", " ", "..", "a/b", "a\\b", "C:", "CON", ".hidden", "a\nb"] {
            assert!(new_folder(&folder, bad).is_err(), "{bad:?}");
            assert!(rename(&folder.join("Bills"), bad).is_err(), "{bad:?}");
        }
        fs::write(folder.join("a.txt"), "one").unwrap();
        fs::write(folder.join("b.txt"), "two").unwrap();
        assert!(rename(&folder.join("a.txt"), "b.txt").is_err());
        assert_eq!(fs::read(folder.join("b.txt")).unwrap(), b"two");
        rename(&folder.join("a.txt"), "c.txt").unwrap();
        rename(&folder.join("c.txt"), "C.txt").unwrap();
        let names: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        assert!(names.iter().any(|entry| entry.file_name() == "C.txt"));
        assert!(rename(&folder.join("none"), "x").is_err());

        let inside = folder.join("Bills");
        let kept = [inside.clone()];
        assert!(may_change(&inside, &kept).is_err() && may_change(&folder, &kept).is_err());
        assert!(may_change(&folder.join("b.txt"), &kept).is_ok());
        assert!(may_change(&folder.join("none"), &kept).is_err());
        assert!(may_change(&inside.join("..").join("Bills"), &kept).is_err());
        assert!(may_change(Path::new("/"), &[]).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_text_is_glimpsed() {
        let path = std::env::temp_dir().join(format!("nexus-glimpse-{}", std::process::id()));
        let of = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            glimpse(&path)
        };
        assert_eq!(of("grüß dich\n".as_bytes()).as_deref(), Some("grüß dich\n"));
        assert_eq!(of(b"\x89PNG\r\n\x1a\n\0"), None);
        assert_eq!(of(b""), None);
        // Cut in the middle of a letter.
        let long = format!("x{}", "é".repeat(GLIMPSE));
        assert_eq!(of(long.as_bytes()).unwrap().len(), GLIMPSE - 1);
        fs::remove_file(&path).unwrap();
        assert_eq!(glimpse(&std::env::temp_dir()), None);
    }
}
