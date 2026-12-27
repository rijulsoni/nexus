//! Locks a computer, puts it to sleep or restarts it later: at a time, or once files that are on
//! their way have arrived. This computer waits, and tells the other one when it is time, so both
//! have to be on and connected by then. One plan for each computer, forgotten when NEXUS ends.
use crate::{App, Reply};
use nexus_phone::Power;
use nexus_transport::browse::Order;
use serde::Serialize;
use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime},
};
use tauri::{async_runtime::spawn, AppHandle, Manager, State};

const LOOK: Duration = Duration::from_secs(1);
const LONGEST: u32 = 24 * 60 * 60;
/// So many looks in a row without files on their way, because some follow others.
const QUIET: u32 = 5;
/// If it is later than this, the computer slept over it, and nobody expects it any more.
const LATE: Duration = Duration::from_secs(10 * 60);
/// So many tries for a connection that is just coming back.
const TRIES: u32 = 60;

#[derive(Default)]
pub struct Later(Mutex<Plans>);
#[derive(Default)]
struct Plans {
    last: u64,
    all: Vec<Plan>,
}
#[derive(Clone)]
struct Plan {
    id: u64,
    /// Absent for this computer.
    peer: Option<String>,
    what: Power,
    /// Absent when it waits for files.
    at: Option<SystemTime>,
    /// Why it was not done. Kept until someone has seen it.
    failed: Option<String>,
}
#[derive(Serialize)]
pub struct View {
    id: u64,
    peer: Option<String>,
    what: Power,
    /// How many seconds are left. Absent when it waits for files.
    left: Option<u64>,
    failed: Option<String>,
}

/// What a look at the clock says.
#[derive(Debug, PartialEq)]
enum Clock {
    Wait,
    Now,
    Missed,
}
fn clock(at: SystemTime, now: SystemTime) -> Clock {
    match now.duration_since(at) {
        Err(_) => Clock::Wait,
        Ok(late) if late > LATE => Clock::Missed,
        Ok(_) => Clock::Now,
    }
}

impl Later {
    fn plans(&self) -> MutexGuard<'_, Plans> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
    /// Takes the place of an earlier one for the same computer.
    fn add(&self, peer: Option<String>, what: Power, at: Option<SystemTime>) -> u64 {
        let mut plans = self.plans();
        plans.all.retain(|plan| plan.peer != peer);
        plans.last += 1;
        let id = plans.last;
        plans.all.push(Plan {
            id,
            peer,
            what,
            at,
            failed: None,
        });
        id
    }
    fn is_on(&self, id: u64) -> bool {
        let plans = self.plans();
        let mut all = plans.all.iter();
        all.any(|plan| plan.id == id && plan.failed.is_none())
    }
    /// Notes how it ended.
    fn done(&self, id: u64, result: Reply<()>) {
        let mut plans = self.plans();
        match result {
            Ok(()) => plans.all.retain(|plan| plan.id != id),
            Err(reason) => {
                if let Some(plan) = plans.all.iter_mut().find(|plan| plan.id == id) {
                    plan.failed = Some(reason);
                }
            }
        }
    }
}

#[tauri::command]
pub fn later_status(app: State<'_, App>) -> Vec<View> {
    let now = SystemTime::now();
    let plans = app.later.plans();
    let view = |plan: &Plan| View {
        id: plan.id,
        peer: plan.peer.clone(),
        what: plan.what,
        left: plan
            .at
            .map(|at| at.duration_since(now).unwrap_or_default().as_secs()),
        failed: plan.failed.clone(),
    };
    plans.all.iter().map(view).collect()
}

/// `seconds` from now, or once the files that are on their way have arrived.
#[tauri::command]
pub fn later_set(
    handle: AppHandle,
    app: State<'_, App>,
    fingerprint: Option<String>,
    what: Power,
    seconds: Option<u32>,
) -> Reply<()> {
    if seconds.is_some_and(|seconds| seconds > LONGEST) {
        return Err("that is more than a day away".into());
    }
    if seconds.is_none() && !app.files.are_moving() {
        return Err("no files are on their way now".into());
    }
    let at = seconds.map(|seconds| SystemTime::now() + Duration::from_secs(seconds.into()));
    let id = app.later.add(fingerprint.clone(), what, at);
    spawn(async move {
        let app = handle.state::<App>();
        let mut quiet = 0;
        let due = loop {
            tokio::time::sleep(LOOK).await;
            if !app.later.is_on(id) {
                return;
            }
            let Some(at) = at else {
                quiet = if app.files.are_moving() { 0 } else { quiet + 1 };
                if quiet < QUIET {
                    continue;
                }
                break match app.files.went_wrong() {
                    true => Err("the files did not all arrive".into()),
                    false => Ok(()),
                };
            };
            match clock(at, SystemTime::now()) {
                Clock::Wait => {}
                Clock::Now => break Ok(()),
                Clock::Missed => break Err("this computer was asleep at that time".into()),
            }
        };
        let result = match due {
            Ok(()) => act(&app, id, fingerprint.as_deref(), what).await,
            Err(reason) => Err(reason),
        };
        app.later.done(id, result);
    });
    Ok(())
}

async fn act(app: &App, id: u64, peer: Option<&str>, what: Power) -> Reply<()> {
    let Some(peer) = peer else {
        return crate::power(what);
    };
    for _ in 0..TRIES {
        if let Some(connection) = app.connection(peer) {
            let order = Order::Power(what);
            return app.files.browsing.order(&connection, order).await;
        }
        tokio::time::sleep(LOOK).await;
        if !app.later.is_on(id) {
            return Ok(());
        }
    }
    Err("it was not connected at that time".into())
}

/// Give up a plan, or put away why it was not done.
#[tauri::command]
pub fn later_cancel(app: State<'_, App>, id: u64) {
    app.later.done(id, Ok(()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_that_was_slept_over_is_missed() {
        let at = SystemTime::now();
        assert_eq!(clock(at, at - LOOK), Clock::Wait);
        assert_eq!(clock(at, at), Clock::Now);
        assert_eq!(clock(at, at + LATE), Clock::Now);
        assert_eq!(clock(at, at + LATE + LOOK), Clock::Missed);
    }

    #[test]
    fn each_computer_has_one_plan() {
        let later = Later::default();
        let peer = || Some("a".to_owned());
        let first = later.add(peer(), Power::Sleep, None);
        let here = later.add(None, Power::Lock, None);
        let next = later.add(peer(), Power::Restart, None);
        assert!(!later.is_on(first) && later.is_on(here) && later.is_on(next));
        later.done(next, Err("it was not connected at that time".into()));
        // It stays to be seen, but nothing happens any more.
        assert!(!later.is_on(next) && later.plans().all.len() == 2);
        later.done(next, Ok(()));
        later.done(here, Ok(()));
        assert!(later.plans().all.is_empty());
    }
}
