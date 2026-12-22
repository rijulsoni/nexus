//! A stand-in computer for testing the mobile app. It prints what a phone sends and never
//! touches the real pointer, keyboard or clipboard. Files go into the folder given as the
//! first argument, or the temporary folder. A path on standard input is sent to the phone,
//! and an empty line stops sending.
use nexus_phone::{start, Control, FromPhone};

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

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let control = Print("text from the computer".into());
    let local = [127, 0, 0, 1].into();
    let folder = std::env::args_os().nth(1);
    let folder = folder.map_or_else(std::env::temp_dir, Into::into);
    let remote = start("Test computer", local, 0, control, || false, &folder)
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
