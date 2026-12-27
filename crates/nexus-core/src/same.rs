//! One folder that two computers keep the same. Each side changes only its own disk, after looking
//! at what the other one has. Nothing is ever deleted or written over: what gives way moves to
//! `.nexus/kept` in the folder. A file that is merely not there means nothing. Only a side that had
//! it, and sees for itself that it is gone, says that it was deleted.
use crate::files::{fresh_file, mark, safe_name};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How many files the folder may have.
pub const MOST: usize = 20_000;
/// How many folders a file may be in.
const DEEPEST: usize = 32;
/// Where the folder keeps what belongs to NEXUS. Hidden files are never passed on.
const OURS: &str = ".nexus";
/// A file that changed just now may still be written.
const SETTLED: Duration = Duration::from_secs(2);
/// So many deleted files at once, and more than half of all, are asked about first.
const MANY: usize = 10;

type Said<T> = Result<T, String>;

/// A file as it was when it was last read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    size: u64,
    /// In nanoseconds since 1970.
    changed: u64,
    hash: String,
}

/// What stays from one start to the next.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    folder: PathBuf,
    /// Marks the folder, so that an empty place where a disk belongs is not taken for it.
    id: String,
    /// The mark of the folder over there. `both` says nothing about another one.
    theirs: String,
    files: BTreeMap<String, Known>,
    /// What both sides had at the same time last, by its SHA-256.
    both: BTreeMap<String, String>,
}

/// A file as one side tells the other about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// With `/` between folders.
    pub path: String,
    /// Empty if it was deleted.
    pub hash: String,
    /// What both had last, if that is known.
    pub both: String,
    pub size: u64,
    pub changed: u64,
}

/// A file to get from the other side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Get {
    pub path: String,
    pub hash: String,
    pub size: u64,
    changed: u64,
    mine: Mine,
}
/// What happens with the file that is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mine {
    None,
    /// It is older, and is kept aside.
    Older,
    /// Both sides changed it, so it stays under another name.
    Changed,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub gets: Vec<Get>,
    /// Files that were deleted over there and did not change here.
    pub gone: Vec<String>,
    /// Files from there for which there is no place here.
    pub blocked: usize,
}

/// What a look into the folder found.
pub struct Scan {
    files: BTreeMap<String, Known>,
    /// Those that cannot be read now, or are still written.
    busy: BTreeSet<String>,
    /// Links, and names that not every system can have.
    skipped: usize,
}

pub struct Same {
    file: PathBuf,
    saved: Saved,
    /// Nothing is known before the first look after a start.
    looked: bool,
    /// Somebody chose another folder or ended it, so nothing is remembered any more.
    closed: bool,
    busy: BTreeSet<String>,
    /// Files that both had and that are not here, in the last look and in the one before too.
    missing: BTreeSet<String>,
    gone: BTreeSet<String>,
    skipped: usize,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}
fn nanoseconds(about: &Metadata) -> u64 {
    let changed = about.modified().ok();
    let since = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |time| u64::try_from(time.as_nanos()).unwrap_or(0))
}
fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn mark_of(folder: &Path) -> PathBuf {
    folder.join(OURS).join("id")
}
fn new_mark(folder: &Path) -> io::Result<String> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(io::Error::other)?;
    let id = hex(&id);
    fs::create_dir_all(folder.join(OURS))?;
    fs::write(mark_of(folder), &id)?;
    Ok(id)
}
fn read_mark(folder: &Path) -> Option<String> {
    let id = fs::read_to_string(mark_of(folder)).ok()?;
    (id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

/// Whether every system can have a file with this name, and shows it.
fn portable(name: &str) -> bool {
    safe_name(name) == name
}
/// Whether a path from the other side stays in the folder.
fn sound(path: &str) -> bool {
    path.split('/').count() <= DEEPEST && path.split('/').all(portable)
}

#[cfg(windows)]
fn hidden(name: &str, about: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    name.starts_with('.') || name.starts_with("~$") || about.file_attributes() & HIDDEN != 0
}
#[cfg(not(windows))]
fn hidden(name: &str, _: &Metadata) -> bool {
    name.starts_with('.') || name.starts_with("~$")
}

/// Whether there is nothing at all. Not being able to tell is not that.
fn is_absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error)
        if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// Reads the whole file. Absent if it cannot be read, or changes meanwhile.
fn read(path: &Path, about: &Metadata) -> Option<Known> {
    let (size, changed) = (about.len(), nanoseconds(about));
    let settled = about.modified().ok()?.elapsed();
    // In the future means only that a clock is wrong.
    if settled.is_ok_and(|time| time < SETTLED) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut sum = Sha256::new();
    let mut piece = vec![0; 256 * 1024];
    loop {
        match file.read(&mut piece).ok()? {
            0 => break,
            some => sum.update(&piece[..some]),
        }
    }
    let after = fs::symlink_metadata(path).ok()?;
    let same = after.is_file() && (after.len(), nanoseconds(&after)) == (size, changed);
    let hash = hex(&sum.finalize());
    same.then_some(Known {
        size,
        changed,
        hash,
    })
}

/// Looks through the folder. Files that did not change since `Look::files` are not read again. Any
/// folder that cannot be read ends it, because its files would seem to be gone.
pub struct Look {
    folder: PathBuf,
    id: String,
    files: BTreeMap<String, Known>,
}
impl Look {
    pub fn run(self) -> Said<Scan> {
        if read_mark(&self.folder).as_ref() != Some(&self.id) {
            return Err("the folder is not there. Is its disk missing?".into());
        }
        let mut scan = Scan {
            files: BTreeMap::new(),
            busy: BTreeSet::new(),
            skipped: 0,
        };
        let mut next = vec![(self.folder.clone(), String::new(), 1)];
        while let Some((folder, before, depth)) = next.pop() {
            let failed = |error: io::Error| format!("cannot read {}: {error}", folder.display());
            for entry in fs::read_dir(&folder).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let path = entry.path();
                // Of a link itself.
                let about = match fs::symlink_metadata(&path) {
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    about => about.map_err(failed)?,
                };
                let name = entry.file_name();
                if hidden(&name.to_string_lossy(), &about) {
                    continue;
                }
                let name = name.to_str().filter(|name| portable(name));
                let (Some(name), true) = (name, about.is_dir() || about.is_file()) else {
                    scan.skipped += 1;
                    continue;
                };
                let inside = format!("{before}{name}");
                if about.is_dir() {
                    if depth == DEEPEST {
                        scan.skipped += 1;
                    } else {
                        next.push((path, format!("{inside}/"), depth + 1));
                    }
                    continue;
                }
                if scan.files.len() + scan.busy.len() == MOST {
                    return Err(format!("the folder has more than {MOST} files"));
                }
                let known = self.files.get(&inside);
                let same = |known: &&Known| {
                    (known.size, known.changed) == (about.len(), nanoseconds(&about))
                };
                match known.filter(same).cloned().or_else(|| read(&path, &about)) {
                    Some(known) => drop(scan.files.insert(inside, known)),
                    None => drop(scan.busy.insert(inside)),
                }
            }
        }
        // A disk that went away on the way takes the mark with it.
        if read_mark(&self.folder).as_ref() != Some(&self.id) {
            return Err("the folder went away".into());
        }
        Ok(scan)
    }
}

impl Same {
    /// Begins with this folder. `file` remembers what both sides had.
    pub fn begin(file: &Path, folder: &Path, home: Option<&Path>) -> Said<Self> {
        let folder = fs::canonicalize(folder).map_err(text)?;
        let home = home.and_then(|home| fs::canonicalize(home).ok());
        if folder.parent().is_none() || home.is_some_and(|home| home.starts_with(&folder)) {
            return Err("Choose a folder of its own, not a whole disk or your home folder.".into());
        }
        if folder.to_str().is_none() || !folder.is_dir() {
            return Err("NEXUS cannot use this folder.".into());
        }
        let id = match read_mark(&folder) {
            Some(id) => id,
            None => new_mark(&folder).map_err(text)?,
        };
        let same = Self::with(
            file,
            Saved {
                folder,
                id,
                theirs: String::new(),
                files: BTreeMap::new(),
                both: BTreeMap::new(),
            },
        );
        same.save()?;
        Ok(same)
    }
    /// Goes on with what was saved.
    pub fn open(file: &Path) -> io::Result<Self> {
        Ok(Self::with(file, serde_json::from_slice(&fs::read(file)?)?))
    }
    fn with(file: &Path, saved: Saved) -> Self {
        Self {
            file: file.to_owned(),
            saved,
            looked: false,
            closed: false,
            busy: BTreeSet::new(),
            missing: BTreeSet::new(),
            gone: BTreeSet::new(),
            skipped: 0,
        }
    }
    pub fn close(&mut self) {
        self.closed = true;
    }
    pub fn save(&self) -> Said<()> {
        if self.closed {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&self.saved).map_err(text)?;
        crate::config::replace(&self.file, &bytes).map_err(text)
    }
    pub fn folder(&self) -> &Path {
        &self.saved.folder
    }
    pub fn kept(&self) -> PathBuf {
        self.saved.folder.join(OURS).join("kept")
    }
    pub fn id(&self) -> &str {
        &self.saved.id
    }
    pub fn count(&self) -> usize {
        self.saved.files.len()
    }
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Reading may take long, so it happens without this. Afterwards comes `looked`.
    pub fn look(&self) -> Look {
        Look {
            folder: self.saved.folder.clone(),
            id: self.saved.id.clone(),
            files: self.saved.files.clone(),
        }
    }
    pub fn looked(&mut self, scan: Scan) {
        let missing: BTreeSet<_> = {
            let here = |path: &&String| scan.files.contains_key(*path) || scan.busy.contains(*path);
            let both = self.saved.both.keys().filter(|path| !here(path));
            // Most disks of a Mac or a PC find a file under its old name after only the case of a
            // letter in it changed.
            let names = scan.files.keys().chain(&scan.busy);
            let names: BTreeSet<_> = names.map(|path| path.to_lowercase()).collect();
            // It may be there as something else, such as a link.
            let absent = both.filter(|path| {
                names.contains(&path.to_lowercase()) || is_absent(&self.place(path))
            });
            absent.cloned().collect()
        };
        // Programs that save a file may take it away for a moment.
        self.gone = missing.intersection(&self.missing).cloned().collect();
        self.missing = missing;
        self.saved.files = scan.files;
        self.busy = scan.busy;
        self.skipped = scan.skipped;
        self.looked = true;
    }

    /// The other side has this folder now. What both had in another one does not count.
    pub fn meet(&mut self, theirs: &str) -> Said<()> {
        if self.saved.theirs == theirs {
            return Ok(());
        }
        self.saved.theirs = theirs.to_owned();
        self.saved.both.clear();
        self.missing.clear();
        self.gone.clear();
        self.save()
    }

    /// What the other side should know. Absent before the first look.
    pub fn index(&self) -> Option<Vec<Entry>> {
        if !self.looked {
            return None;
        }
        let both = |path: &String| self.saved.both.get(path).cloned().unwrap_or_default();
        let here = self.saved.files.iter().map(|(path, known)| Entry {
            path: path.clone(),
            hash: known.hash.clone(),
            both: both(path),
            size: known.size,
            changed: known.changed,
        });
        let gone = self.gone.iter().map(|path| Entry {
            path: path.clone(),
            both: both(path),
            ..Entry::default()
        });
        Some(here.chain(gone).collect())
    }

    /// Where the file with this content is, if the other side was told of it.
    pub fn find(&self, path: &str, hash: &str) -> Option<PathBuf> {
        let known = self.saved.files.get(path)?;
        (known.hash == hash).then(|| self.place(path))
    }
    fn place(&self, path: &str) -> PathBuf {
        let mut place = self.saved.folder.clone();
        place.extend(path.split('/'));
        place
    }

    /// Compares both sides, and notes what they have in common. Both come to the same view of who
    /// changed what, so that only one of them acts.
    pub fn plan(&mut self, theirs: &[Entry]) -> Plan {
        let mut plan = Plan::default();
        if !self.looked {
            return plan;
        }
        let mut there = BTreeSet::new();
        for entry in theirs.iter().take(2 * MOST) {
            let Entry {
                path, hash, both, ..
            } = entry;
            if !sound(path) || !(hash.is_empty() || is_hash(hash)) || self.busy.contains(path) {
                there.insert(path);
                continue;
            }
            let mine = self.saved.files.get(path);
            if hash.is_empty() {
                if is_hash(both) && mine.is_some_and(|mine| mine.hash == *both) {
                    plan.gone.push(path.clone());
                }
                continue;
            }
            there.insert(path);
            let last = self.saved.both.get(path);
            let get = |mine| Get {
                path: path.clone(),
                hash: hash.clone(),
                size: entry.size,
                changed: entry.changed,
                mine,
            };
            let Some(mine) = mine else {
                // Otherwise it was deleted here, and the other side will find out.
                if last != Some(hash) {
                    if is_absent(&self.place(path)) {
                        plan.gets.push(get(Mine::None));
                    } else {
                        plan.blocked += 1;
                    }
                }
                continue;
            };
            if mine.hash == *hash {
                self.saved.both.insert(path.clone(), hash.clone());
                continue;
            }
            let is_old = |hash: &String| last == Some(hash) || both == hash;
            match (is_old(&mine.hash), is_old(hash)) {
                (true, false) => plan.gets.push(get(Mine::Older)),
                (false, true) => {}
                // The later one keeps the name. The other side sees it the same way.
                _ => {
                    if (mine.changed, &mine.hash) < (entry.changed, hash) {
                        plan.gets.push(get(Mine::Changed));
                    }
                }
            }
        }
        // Gone on both sides, so there is nothing more to say about it.
        let over = |path: &String| self.gone.contains(path) && !there.contains(path);
        let over: Vec<_> = self
            .saved
            .both
            .keys()
            .filter(|path| over(path))
            .cloned()
            .collect();
        for path in over {
            self.saved.both.remove(&path);
            self.gone.remove(&path);
            self.missing.remove(&path);
        }
        plan
    }

    /// Whether so much was deleted that it may be a mistake.
    pub fn is_much(&self, plan: &Plan) -> bool {
        plan.gone.len() >= MANY && plan.gone.len() * 2 > self.count()
    }

    /// Says no to what was deleted over there: as if this were a new folder, the other side gets
    /// all of it again.
    pub fn refuse(&mut self) -> Said<()> {
        self.saved.id = new_mark(&self.saved.folder).map_err(text)?;
        self.saved.both.clear();
        self.missing.clear();
        self.gone.clear();
        self.save()
    }

    /// Whether the file is still the one that was read.
    fn unchanged(&self, path: &str) -> bool {
        let known = self.saved.files.get(path);
        let about = fs::symlink_metadata(self.place(path)).ok();
        known.zip(about).is_some_and(|(known, about)| {
            about.is_file() && (known.size, known.changed) == (about.len(), nanoseconds(&about))
        })
    }

    /// Moves a file aside. Returns where it is now.
    fn keep(&self, path: &str) -> Said<PathBuf> {
        let mut folder = self.kept().join(day(SystemTime::now()));
        let mut parts: Vec<_> = path.split('/').collect();
        let name = parts.pop().unwrap_or_default();
        folder.extend(parts);
        fs::create_dir_all(&folder).map_err(text)?;
        let (claimed, place) = fresh_file(&folder, name).map_err(text)?;
        drop(claimed);
        if let Err(error) = fs::rename(self.place(path), &place) {
            let _ = fs::remove_file(&place);
            return Err(format!("cannot move {path}: {error}"));
        }
        Ok(place)
    }

    /// Carries out that a file was deleted over there.
    pub fn let_go(&mut self, path: &str) -> Said<()> {
        if !self.unchanged(path) {
            return Err(format!("{path} changed just now"));
        }
        self.keep(path)?;
        self.saved.files.remove(path);
        self.saved.both.remove(path);
        // Only folders without anything in them can be removed this way.
        let place = self.place(path);
        for folder in place.ancestors().skip(1) {
            if folder == self.saved.folder || fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// Where a file from the other side is written first.
    pub fn part(&self) -> Said<(File, PathBuf)> {
        if read_mark(&self.saved.folder).as_ref() != Some(&self.saved.id) {
            return Err("the folder is not there".into());
        }
        let folder = self.saved.folder.join(OURS);
        fresh_file(&folder, "arriving").map_err(text)
    }
    /// Deletes what was left when an arrival broke off.
    pub fn sweep(&self) {
        let folder = fs::read_dir(self.saved.folder.join(OURS));
        for entry in folder.into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("arriving") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Makes the folders for a file, and goes through no link on the way.
    fn make_way(&self, path: &str) -> Said<()> {
        let mut folder = self.saved.folder.clone();
        let mut parts: Vec<_> = path.split('/').collect();
        parts.pop();
        for part in parts {
            folder.push(part);
            match fs::symlink_metadata(&folder) {
                Ok(about) if about.is_dir() => {}
                Ok(_) => return Err(format!("there is no place for {path}")),
                Err(_) => fs::create_dir(&folder).map_err(text)?,
            }
        }
        Ok(())
    }

    /// Gives the file that arrived in `part`, and has the right content, its place.
    pub fn put(&mut self, get: &Get, part: &Path) -> Said<()> {
        let done = self.put_there(get, part);
        if done.is_err() {
            let _ = fs::remove_file(part);
        }
        done
    }
    fn put_there(&mut self, get: &Get, part: &Path) -> Said<()> {
        let path = &*get.path;
        if !sound(path) {
            return Err("this is no name for a file".into());
        }
        self.make_way(path)?;
        let place = self.place(path);
        // Not every disk can keep these.
        let _ = mark(part);
        let changed = UNIX_EPOCH + Duration::from_nanos(get.changed);
        let _ = OpenOptions::new()
            .write(true)
            .open(part)
            .and_then(|file| file.set_modified(changed));
        let moved = match get.mine {
            Mine::None => None,
            _ if !self.unchanged(path) => return Err(format!("{path} changed just now")),
            Mine::Older => Some(self.keep(path)?),
            Mine::Changed => Some(self.rename(path)?),
        };
        let put = || {
            // Fails if anything is there, and nothing can take the place in between.
            drop(
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&place)?,
            );
            fs::rename(part, &place).inspect_err(|_| drop(fs::remove_file(&place)))
        };
        if let Err(error) = put() {
            if let Some(moved) = moved.filter(|_| is_absent(&place)) {
                let _ = fs::rename(moved, &place);
            }
            return Err(format!("cannot write {path}: {error}"));
        }
        let about = fs::symlink_metadata(&place).map_err(text)?;
        let known = Known {
            size: about.len(),
            changed: nanoseconds(&about),
            hash: get.hash.clone(),
        };
        self.saved.files.insert(path.to_owned(), known);
        self.saved.both.insert(path.to_owned(), get.hash.clone());
        self.missing.remove(path);
        self.gone.remove(path);
        Ok(())
    }
    /// Both sides changed the file. This one stays next to the other, and goes there as a new one.
    fn rename(&self, path: &str) -> Said<PathBuf> {
        let place = self.place(path);
        let folder = place.parent().unwrap_or(&self.saved.folder);
        let name = path.rsplit('/').next().unwrap_or_default();
        let (stem, kind) = match name.rfind('.') {
            Some(at) if at > 0 => name.split_at(at),
            _ => (name, ""),
        };
        // Room for the rest of the name.
        let stem: String = stem.chars().take(90).collect();
        let name = format!("{stem} (other version){kind}");
        let (claimed, new) = fresh_file(folder, &name).map_err(text)?;
        drop(claimed);
        if let Err(error) = fs::rename(&place, &new) {
            let _ = fs::remove_file(&new);
            return Err(format!("cannot rename {path}: {error}"));
        }
        Ok(new)
    }
}

/// Such as 2026-12-26, in universal time.
fn day(time: SystemTime) -> String {
    let days = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400;
    // Years that begin in March have the leap day at their end.
    let days = days as i64 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Side {
        root: PathBuf,
        same: Same,
    }
    impl Side {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("nexus-same-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("folder")).unwrap();
            let same = Same::begin(&root.join("same.json"), &root.join("folder"), None).unwrap();
            Self { root, same }
        }
        fn at(&self, path: &str) -> PathBuf {
            self.root.join("folder").join(path)
        }
        /// Written so many seconds ago.
        fn write(&self, path: &str, what: &str, ago: u64) {
            fs::create_dir_all(self.at(path).parent().unwrap()).unwrap();
            fs::write(self.at(path), what).unwrap();
            let file = OpenOptions::new().write(true).open(self.at(path)).unwrap();
            let then = SystemTime::now() - Duration::from_secs(ago);
            file.set_modified(then).unwrap();
        }
        fn look(&mut self) {
            let scan = self.same.look().run().unwrap();
            self.same.looked(scan);
        }
        /// What anyone sees in the folder, with the content.
        fn all(&self) -> Vec<String> {
            let mut all: Vec<_> = tree(&self.root.join("folder"))
                .into_iter()
                .filter(|line| !line.starts_with(OURS))
                .collect();
            all.sort();
            all
        }
        fn kept(&self) -> Vec<String> {
            let mut all: Vec<_> = tree(&self.same.kept())
                .into_iter()
                // Without the day.
                .map(|line| line.split_once('/').unwrap().1.to_owned())
                .collect();
            all.sort();
            all
        }
    }
    impl Drop for Side {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    fn tree(folder: &Path) -> Vec<String> {
        let mut all = Vec::new();
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().into_string().unwrap();
            if entry.file_type().unwrap().is_dir() {
                let inside = tree(&entry.path());
                all.extend(inside.into_iter().map(|line| format!("{name}/{line}")));
            } else {
                let what = fs::read_to_string(entry.path()).unwrap();
                all.push(format!("{name}={what}"));
            }
        }
        all
    }
    /// One side looks at the other and acts.
    fn turn(me: &mut Side, other: &mut Side) -> Plan {
        me.look();
        other.look();
        let theirs = other.same.index().unwrap();
        me.same.meet(other.same.id()).unwrap();
        other.same.meet(me.same.id()).unwrap();
        let plan = me.same.plan(&theirs);
        for path in &plan.gone {
            me.same.let_go(path).unwrap();
        }
        for get in &plan.gets {
            let from = other.same.find(&get.path, &get.hash).unwrap();
            let (_, part) = me.same.part().unwrap();
            fs::copy(from, &part).unwrap();
            me.same.put(get, &part).unwrap();
        }
        me.same.save().unwrap();
        plan
    }
    /// Until nothing changes any more.
    fn settle(a: &mut Side, b: &mut Side) {
        for _ in 0..5 {
            turn(a, b);
            turn(b, a);
        }
        assert_eq!(a.all(), b.all());
        assert_eq!(turn(a, b), Plan::default());
        assert_eq!(turn(b, a), Plan::default());
    }
    fn two(name: &str) -> (Side, Side) {
        (
            Side::new(&format!("{name}-a")),
            Side::new(&format!("{name}-b")),
        )
    }

    #[test]
    fn new_changed_and_deleted_files_go_both_ways() {
        let (mut a, mut b) = two("ways");
        a.write("one.txt", "1", 100);
        a.write("deep/er/two.txt", "2", 100);
        b.write("three.txt", "3", 100);
        settle(&mut a, &mut b);
        assert_eq!(a.all(), ["deep/er/two.txt=2", "one.txt=1", "three.txt=3"]);
        assert!(a.kept().is_empty() && b.kept().is_empty());

        // Even if the clock is behind.
        b.write("one.txt", "new", 5000);
        settle(&mut a, &mut b);
        assert_eq!(a.all()[1], "one.txt=new");
        assert_eq!(a.kept(), ["one.txt=1"]);

        fs::remove_file(a.at("deep/er/two.txt")).unwrap();
        settle(&mut a, &mut b);
        assert_eq!(b.all(), ["one.txt=new", "three.txt=3"]);
        assert_eq!(b.kept(), ["deep/er/two.txt=2"]);
        assert!(!b.at("deep").exists());

        // It may come back.
        b.write("deep/er/two.txt", "2", 50);
        settle(&mut a, &mut b);
        assert_eq!(a.all().len(), 3);
    }

    #[test]
    fn a_name_that_only_changes_its_case_goes_over_as_well() {
        let (mut a, mut b) = two("case");
        a.write("Bill.txt", "1", 100);
        a.write("Docs/one.txt", "2", 100);
        a.write("other.txt", "3", 100);
        settle(&mut a, &mut b);
        fs::rename(a.at("Bill.txt"), a.at("bill.txt")).unwrap();
        fs::rename(a.at("Docs"), a.at("docs")).unwrap();
        settle(&mut a, &mut b);
        assert_eq!(b.all(), ["bill.txt=1", "docs/one.txt=2", "other.txt=3"]);
        assert_eq!(b.kept(), ["Bill.txt=1", "Docs/one.txt=2"]);
        assert!(a.kept().is_empty());
    }

    #[test]
    fn a_change_is_stronger_than_a_deletion_and_two_changes_both_stay() {
        let (mut a, mut b) = two("both");
        a.write("x.txt", "old", 100);
        a.write("y.txt", "old", 100);
        a.write("gone.txt", "old", 100);
        settle(&mut a, &mut b);
        a.write("x.txt", "from a", 50);
        b.write("x.txt", "from b", 40);
        fs::remove_file(a.at("y.txt")).unwrap();
        b.write("y.txt", "wanted", 40);
        for side in [&a, &b] {
            fs::remove_file(side.at("gone.txt")).unwrap();
        }
        settle(&mut a, &mut b);
        let all = [
            "x (other version).txt=from a",
            "x.txt=from b",
            "y.txt=wanted",
        ];
        assert_eq!(a.all(), all);
        assert!(a.same.saved.both.len() == 3 && b.same.saved.both.len() == 3);
    }

    #[test]
    fn two_folders_that_were_there_before_lose_nothing() {
        let (mut a, mut b) = two("before");
        a.write("same.txt", "s", 100);
        b.write("same.txt", "s", 90);
        a.write("x.txt", "a", 30);
        b.write("x.txt", "b", 60);
        settle(&mut a, &mut b);
        let all = ["same.txt=s", "x (other version).txt=b", "x.txt=a"];
        assert_eq!(a.all(), all);
    }

    #[test]
    fn an_empty_or_missing_folder_deletes_nothing() {
        let (mut a, mut b) = two("disk");
        a.write("one.txt", "1", 100);
        settle(&mut a, &mut b);
        // The disk is not there, and then an empty folder is in its place.
        let away = a.root.join("away");
        fs::rename(a.root.join("folder"), &away).unwrap();
        assert!(a.same.look().run().is_err());
        fs::create_dir(a.root.join("folder")).unwrap();
        assert!(a.same.look().run().is_err());
        assert!(a.same.part().is_err());
        // Someone chooses that empty folder.
        a.same = Same::begin(&a.root.join("same.json"), &a.root.join("folder"), None).unwrap();
        settle(&mut a, &mut b);
        assert_eq!(a.all(), ["one.txt=1"]);
        assert!(b.kept().is_empty());
    }

    #[test]
    fn a_file_must_be_missing_twice() {
        let (mut a, mut b) = two("twice");
        a.write("one.txt", "1", 100);
        settle(&mut a, &mut b);
        // As when a program saves it anew.
        fs::remove_file(a.at("one.txt")).unwrap();
        a.look();
        assert!(a.same.index().unwrap().is_empty());
        assert_eq!(turn(&mut b, &mut a).gone, ["one.txt"]);
        // What is still being written is not passed on, and not gone either.
        let (mut a, mut b) = two("written");
        a.write("one.txt", "1", 100);
        settle(&mut a, &mut b);
        a.write("one.txt", "half", 0);
        a.look();
        a.look();
        assert!(a.same.index().unwrap().is_empty());
    }

    #[test]
    fn much_that_was_deleted_can_be_refused() {
        let (mut a, mut b) = two("much");
        for number in 0..MANY {
            a.write(&format!("{number}.txt"), "x", 100);
        }
        settle(&mut a, &mut b);
        for number in 0..MANY {
            fs::remove_file(a.at(&format!("{number}.txt"))).unwrap();
        }
        a.look();
        a.look();
        b.look();
        let plan = b.same.plan(&a.same.index().unwrap());
        assert!(plan.gone.len() == MANY && b.same.is_much(&plan));
        b.same.refuse().unwrap();
        settle(&mut a, &mut b);
        assert_eq!(a.all().len(), MANY);
    }

    #[test]
    fn it_goes_on_after_a_restart() {
        let (mut a, mut b) = two("restart");
        a.write("one.txt", "1", 100);
        settle(&mut a, &mut b);
        a.same = Same::open(&a.root.join("same.json")).unwrap();
        assert!(a.same.index().is_none());
        fs::remove_file(a.at("one.txt")).unwrap();
        settle(&mut a, &mut b);
        assert!(b.all().is_empty());
        assert_eq!(b.kept(), ["one.txt=1"]);
    }

    #[test]
    fn what_changes_at_the_last_moment_stays() {
        let (mut a, mut b) = two("moment");
        a.write("one.txt", "1", 100);
        a.write("two.txt", "2", 100);
        settle(&mut a, &mut b);
        b.write("one.txt", "new", 50);
        fs::remove_file(b.at("two.txt")).unwrap();
        b.look();
        b.look();
        a.look();
        let plan = a.same.plan(&b.same.index().unwrap());
        a.write("one.txt", "mine", 10);
        a.write("two.txt", "mine", 10);
        let (_, part) = a.same.part().unwrap();
        assert!(a.same.put(&plan.gets[0], &part).is_err());
        assert!(!part.exists());
        assert!(a.same.let_go("two.txt").is_err());
        assert_eq!(a.all(), ["one.txt=mine", "two.txt=mine"]);
    }

    #[test]
    fn a_path_from_elsewhere_stays_in_the_folder() {
        let mut a = Side::new("path");
        a.look();
        let hash = "a".repeat(64);
        let bad = [
            "../x",
            "/x",
            "a/../../x",
            "",
            "a//b",
            ".nexus/id",
            ".hidden",
            "C:/x",
            "a\\b",
            "x.",
            "CON",
            "a\u{202e}b",
        ];
        let entry = |path: &str| Entry {
            path: path.into(),
            hash: hash.clone(),
            ..Entry::default()
        };
        let all: Vec<_> = bad.iter().map(|path| entry(path)).collect();
        assert_eq!(a.same.plan(&all), Plan::default());
        let deep = vec!["a"; DEEPEST + 1].join("/");
        assert!(a.same.plan(&[entry(&deep)]).gets.is_empty());
        // Even if the plan were wrong.
        for path in bad {
            let (_, part) = a.same.part().unwrap();
            let get = Get {
                path: path.into(),
                hash: hash.clone(),
                size: 0,
                changed: 0,
                mine: Mine::None,
            };
            assert!(a.same.put(&get, &part).is_err(), "{path}");
        }
        #[cfg(unix)]
        {
            let outside = a.root.join("outside");
            fs::create_dir(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, a.at("link")).unwrap();
            a.look();
            assert_eq!(a.same.skipped(), 1);
            let plan = a.same.plan(&[entry("link/x"), entry("link")]);
            assert_eq!((plan.gets.len(), plan.blocked), (1, 1));
            let (_, part) = a.same.part().unwrap();
            assert!(a.same.put(&plan.gets[0], &part).is_err());
            assert!(tree(&outside).is_empty());
        }
    }

    #[test]
    fn a_whole_disk_or_home_is_no_folder_for_this() {
        let side = Side::new("home");
        let (file, home) = (side.root.join("x.json"), side.at(""));
        assert!(Same::begin(&file, &side.root, Some(&home)).is_err());
        assert!(Same::begin(&file, &home, Some(&home)).is_err());
        assert!(Same::begin(&file, Path::new("/"), None).is_err());
        assert!(!file.exists() && !side.root.join(OURS).exists());
    }

    #[test]
    fn days_are_right() {
        let at = |days: u64| day(UNIX_EPOCH + Duration::from_secs(days * 86_400 + 5));
        assert_eq!(at(0), "1970-01-01");
        assert_eq!(at(19_782), "2024-02-29");
        assert_eq!(at(20_813), "2026-12-26");
    }
}
