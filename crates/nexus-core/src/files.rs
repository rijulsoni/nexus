//! Files that another device sends. They only ever become new files in one folder.
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

const MAX_NAME: usize = 120;

/// A file that is still arriving. Dropping it deletes what came so far.
pub struct Incoming {
    folder: PathBuf,
    name: String,
    partial: PathBuf,
    file: Option<File>,
    size: u64,
    pub received: u64,
}

impl Incoming {
    pub fn create(folder: &Path, name: &str, size: u64) -> io::Result<Self> {
        let mut tag = [0u8; 8];
        getrandom::fill(&mut tag).map_err(io::Error::other)?;
        let partial = folder.join(format!(".nexus-{:016x}.part", u64::from_ne_bytes(tag)));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)?;
        Ok(Self {
            folder: folder.to_owned(),
            name: safe_name(name),
            partial,
            file: Some(file),
            size,
            received: 0,
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let received = self.received + bytes.len() as u64;
        if received > self.size {
            return Err(io::Error::other("more arrived than was announced"));
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("the file is closed"))?;
        file.write_all(bytes)?;
        self.received = received;
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.received == self.size
    }

    /// Give the finished file its name, without ever replacing another file.
    pub fn finish(mut self) -> io::Result<PathBuf> {
        // Windows cannot rename a file that is still open.
        drop(self.file.take());
        // Claim the name first, so that nothing else can take it in between.
        let (claimed, target) = fresh_file(&self.folder, &self.name)?;
        drop(claimed);
        if let Err(error) = std::fs::rename(&self.partial, &target) {
            let _ = std::fs::remove_file(&target);
            return Err(error);
        }
        Ok(target)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        drop(self.file.take());
        // Already gone when the file was finished.
        let _ = std::fs::remove_file(&self.partial);
    }
}

/// A new, empty file with a safe name, never one that was there before.
pub fn fresh_file(folder: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let name = safe_name(name);
    for number in 1..1000 {
        let path = folder.join(numbered(&name, number));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("too many files have this name"))
}

/// A new folder with a safe name, never one that was there before.
pub fn fresh_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let name = safe_name(name);
    for number in 1..1000 {
        let path = parent.join(numbered(&name, number));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("too many folders have this name"))
}

fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 12 => name.split_at(at),
        _ => (name, ""),
    }
}

fn numbered(name: &str, number: u32) -> String {
    if number == 1 {
        return name.to_owned();
    }
    let (stem, extension) = split(name);
    format!("{stem} {number}{extension}")
}

/// A visible, plain file name, whatever the other device sent.
pub fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"|?*"#.contains(*c))
        // These reorder text, which can disguise the real extension.
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let (stem, extension) = split(name);
    let stem: String = stem.chars().take(MAX_NAME).collect();
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let numbered_device = ["COM", "LPT"].iter().any(|kind| {
        device
            .strip_prefix(kind)
            .is_some_and(|rest| rest.chars().count() == 1)
    });
    if stem.is_empty() {
        format!("file{extension}")
    } else if numbered_device || ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) {
        // Windows would open a device instead of a file.
        format!("_{stem}{extension}")
    } else {
        format!("{stem}{extension}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_file_never_replaces_another() {
        let folder = std::env::temp_dir().join(format!("nexus-fresh-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let make = || fresh_file(&folder, "../A.png").unwrap().1;
        assert_eq!(make(), folder.join("A.png"));
        assert_eq!(make(), folder.join("A 2.png"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_stay_inside_the_folder() {
        for (name, safe) in [
            ("photo.jpg", "photo.jpg"),
            ("../../.ssh/authorized_keys", "authorized_keys"),
            ("C:\\Windows\\evil.exe", "evil.exe"),
            (".zshrc", "zshrc"),
            ("..", "file"),
            ("", "file"),
            ("नमक 👋.png", "नमक 👋.png"),
            ("invoice\u{202e}fdp.exe", "invoicefdp.exe"),
            ("a\0b\n.txt", "ab.txt"),
            ("con.txt", "_con.txt"),
            ("com1", "_com1"),
            ("command.txt", "command.txt"),
        ] {
            assert_eq!(safe_name(name), safe, "{name:?}");
        }
        let long = safe_name(&("x".repeat(500) + ".jpeg"));
        assert!(long.len() == MAX_NAME + 5 && long.ends_with(".jpeg"));
    }
}
