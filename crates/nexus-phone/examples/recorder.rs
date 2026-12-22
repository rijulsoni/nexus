//! A stand-in computer for testing the mobile app. It prints what a phone sends and never
//! touches the real pointer, keyboard or clipboard. Files go into the folder given as the
//! first argument, or the temporary folder.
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
    std::future::pending::<()>().await;
}
