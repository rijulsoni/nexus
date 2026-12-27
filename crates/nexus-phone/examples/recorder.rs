//! A stand-in computer for testing the mobile app. It prints what a phone sends and never
//! touches the real pointer, keyboard or clipboard. Files go into the folder given as the
//! first argument, or the temporary folder. A path on standard input is sent to the phone,
//! and an empty line stops sending. Its screen is made up, or comes from the file in `NEXUS_PICTURES`:
//! pictures of H.264, each after its size in four bytes and a byte that is 1 when it is whole.
use nexus_phone::{start, Computer, Control, Entry, Folder, FromPhone, Picture, View};
use std::{path::Path, sync::Arc};
use tokio::sync::mpsc;

struct Print(String);
impl Control for Print {
    fn apply(&mut self, input: &FromPhone) -> Result<(), String> {
        println!("{input:?}");
        if let FromPhone::SetClip { s } = input {
            self.0 = s.clone();
        }
        Ok(())
    }
    fn release(&mut self) {
        println!("release");
    }
    fn clipboard(&mut self) -> Result<String, String> {
        Ok(self.0.clone())
    }
    fn apps(&mut self) -> Vec<String> {
        ["Google Chrome", "Notes", "Safari", "Visual Studio Code"]
            .map(Into::into)
            .to_vec()
    }
}

fn pictures() -> Vec<Picture> {
    let Some(path) = std::env::var_os("NEXUS_PICTURES") else {
        let made = |index: usize| Picture {
            whole: index == 0,
            data: (0..if index == 0 { 200_000 } else { 100 })
                .map(|at| ((at + index) % 251) as u8)
                .collect(),
        };
        return (0..100).map(made).collect();
    };
    let bytes = std::fs::read(path).expect("could not read the pictures");
    let mut rest = bytes.as_slice();
    let mut all = Vec::new();
    while let [a, b, c, d, whole, more @ ..] = rest {
        let (data, after) = more.split_at(u32::from_be_bytes([*a, *b, *c, *d]) as usize);
        all.push(Picture {
            whole: *whole == 1,
            data: data.to_vec(),
        });
        rest = after;
    }
    all
}

fn show() -> Result<View, String> {
    let (give, frames) = mpsc::channel(1);
    std::thread::spawn(move || {
        for picture in pictures().into_iter().cycle() {
            std::thread::sleep(std::time::Duration::from_millis(16));
            if give.blocking_send(Ok(picture)).is_err() {
                return println!("looked away");
            }
        }
    });
    // A tone, in pieces of 20 milliseconds.
    let (play, sounds) = mpsc::channel(8);
    std::thread::spawn(move || {
        let mut at = 0u32;
        let begun = std::time::Instant::now();
        loop {
            let piece = (0..960).flat_map(|_| {
                at += 1;
                let value = (f64::from(at) * 440. * std::f64::consts::TAU / 48_000.).sin();
                let two = ((value * 8000.) as i16).to_le_bytes();
                [two, two].concat()
            });
            if play.blocking_send(piece.collect()).is_err() {
                return;
            }
            let due = std::time::Duration::from_millis(u64::from(at / 48));
            std::thread::sleep(due.saturating_sub(begun.elapsed()));
        }
    });
    Ok(View {
        pictures: frames,
        sounds,
        displays: 2,
        resize: Box::new(|width, height, display| println!("room {width} {height} on {display}")),
        quality: Box::new(|_| {}),
    })
}

/// Only the folder for files, which is called Downloads where one begins.
fn look(place: Option<&Path>, home: &Path) -> Result<Folder, String> {
    let entry = |name: String, path: &Path, folder, size| Entry {
        name,
        path: path.to_string_lossy().into(),
        folder,
        size,
    };
    let Some(place) = place else {
        return Ok(Folder {
            folder: String::new(),
            parent: String::new(),
            entries: vec![entry("Downloads".into(), home, true, 0)],
            more: false,
        });
    };
    let mut entries = Vec::new();
    for file in std::fs::read_dir(place).map_err(|_| "there is no such folder")? {
        let file = file.map_err(|error| error.to_string())?;
        let about = file.metadata().map_err(|error| error.to_string())?;
        let name = file.file_name().to_string_lossy().into_owned();
        entries.push(entry(name, &file.path(), about.is_dir(), about.len()));
    }
    entries.sort_by(|a, b| (!a.folder, &a.name).cmp(&(!b.folder, &b.name)));
    Ok(Folder {
        folder: place.to_string_lossy().into(),
        parent: place
            .parent()
            .filter(|_| place != home)
            .map_or(String::new(), |up| up.to_string_lossy().into()),
        entries,
        more: false,
    })
}

/// In that folder and all inside.
fn find(place: Option<&Path>, words: &str, home: &Path) -> Result<Folder, String> {
    let place = place.unwrap_or(home);
    let mut found = look(Some(place), home)?;
    let inside: Vec<_> = found.entries.iter().filter(|one| one.folder).collect();
    let mut deeper = Vec::new();
    for folder in inside {
        deeper.extend(find(Some(Path::new(&folder.path)), words, home)?.entries);
    }
    let words = words.to_lowercase();
    found
        .entries
        .retain(|one| one.name.to_lowercase().contains(&words));
    found.entries.extend(deeper);
    Ok(found)
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let control = Print("text from the computer".into());
    let local = [127, 0, 0, 1].into();
    let folder = std::env::args_os().nth(1);
    let folder = folder.map_or_else(std::env::temp_dir, Into::into);
    let computer = Computer {
        locked: || false,
        show: Box::new(show),
        power: |what| {
            println!("{what:?}");
            Ok(())
        },
        look: {
            let folder = folder.clone();
            Arc::new(move |place| look(place, &folder))
        },
        find: {
            let folder = folder.clone();
            Arc::new(move |place, words, _| find(place, words, &folder))
        },
        tell: Box::new(|_, _| {}),
    };
    let remote = start("Test computer", local, 0, control, &folder, computer)
        .await
        .expect("could not start");
    println!("{}", remote.link());
    let watch = async {
        let mut last = None;
        loop {
            let sent = remote.sent();
            if let Some(sent) = sent.as_ref().filter(|_| sent != last) {
                println!("sent {}: {:?}", sent.name, sent.error);
            }
            last = sent;
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let orders = async {
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let _ = tell.send(line);
            }
        });
        while let Some(line) = told.recv().await {
            if line.is_empty() {
                remote.stop_sending();
            } else if !remote.send_files(vec![line.into()]) {
                println!("no phone");
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::join!(watch, orders);
}
