//! Which version of NEXUS the connected computers run, and on what system. Control and the screen
//! need the same one on both sides.
use crate::App;
use nexus_transport::{
    about::{self, About},
    control::Connection,
};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn, AppHandle, Manager};

/// A version that says nothing for so long is from before they said anything.
const PATIENCE: Duration = Duration::from_secs(5);

/// By the number of the connection.
#[derive(Default)]
pub struct Versions(Mutex<HashMap<usize, Met>>);
struct Met {
    since: Instant,
    about: Option<About>,
}

impl Versions {
    /// How the version at the other end compares, unless it is the same or not known yet, and the
    /// system there.
    pub fn of(&self, connection: &Connection) -> (Option<&'static str>, Option<&'static str>) {
        self.0
            .lock()
            .unwrap()
            .get(&connection.stable_id())
            .map_or((None, None), |met| {
                view(met.about, met.since.elapsed() > PATIENCE)
            })
    }
}

fn view(about: Option<About>, late: bool) -> (Option<&'static str>, Option<&'static str>) {
    use nexus_control::habits::System;
    use std::cmp::Ordering;
    let Some(about) = about else {
        // It may still fit.
        return (late.then_some("silent"), None);
    };
    let version = match about.compared() {
        Ordering::Less => Some("older"),
        Ordering::Equal => None,
        Ordering::Greater => Some("newer"),
    };
    let system = about.system.map(|system| match system {
        System::Mac => "mac",
        System::Windows => "windows",
    });
    (version, system)
}

/// A connection opened: tells the other computer about this one, and waits to hear from it.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn met(handle: &AppHandle, connection: &Connection) {
    let (handle, connection) = (handle.clone(), connection.clone());
    let id = connection.stable_id();
    let met = Met {
        since: Instant::now(),
        about: None,
    };
    let app = handle.state::<App>();
    app.versions.0.lock().unwrap().insert(id, met);
    spawn(async move {
        // If it cannot be told, the connection is about to end.
        let _ = about::tell(&connection, About::here()).await;
        connection.closed().await;
        let app = handle.state::<App>();
        app.versions.0.lock().unwrap().remove(&id);
    });
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn heard(
    handle: &AppHandle,
    connection: &Connection,
    mut stream: nexus_transport::mic::Stream,
) {
    let (handle, id) = (handle.clone(), connection.stable_id());
    spawn(async move {
        let about = about::read(&mut stream).await;
        let app = handle.state::<App>();
        if let Some(met) = app.versions.0.lock().unwrap().get_mut(&id) {
            met.about = about.or(met.about);
        };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_version_that_differs_is_named() {
        let here = About::here();
        let system = here
            .system
            .map(|_| if cfg!(windows) { "windows" } else { "mac" });
        assert_eq!(view(Some(here), true), (None, system));
        for (version, wanted) in [(here.version - 1, "older"), (here.version + 1, "newer")] {
            let about = About { version, ..here };
            assert_eq!(view(Some(about), false).0, Some(wanted));
        }
        assert_eq!(view(None, false), (None, None));
        assert_eq!(view(None, true), (Some("silent"), None));
    }
}
