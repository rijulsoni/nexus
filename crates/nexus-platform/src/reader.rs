//! What capture does with an event, the same on every system.
use crate::Ended;
use nexus_control::{Button, Event};
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// This computer handles the event as usual.
    Pass,
    /// Only the other computer gets it.
    Take,
    Stop(Ended),
}

/// Hands events on. Knows nothing of the system they come from.
pub(crate) struct Reader {
    /// Keys and buttons that went down while capturing.
    pub keys: BTreeSet<u32>,
    pub buttons: BTreeSet<Button>,
    /// Returns false when the event could not be handed on.
    pub give: Box<dyn FnMut(Event) -> bool + Send>,
}

impl Reader {
    pub fn new(give: impl FnMut(Event) -> bool + Send + 'static) -> Self {
        Self {
            keys: BTreeSet::new(),
            buttons: BTreeSet::new(),
            give: Box::new(give),
        }
    }

    pub fn give(&mut self, event: Event) -> Verdict {
        if (self.give)(event) {
            Verdict::Take
        } else {
            Verdict::Stop(Ended::Receiver)
        }
    }

    pub fn button(&mut self, button: Button, down: bool) -> Verdict {
        if down {
            self.buttons.insert(button);
        } else if !self.buttons.remove(&button) {
            return Verdict::Pass;
        }
        self.give(Event::Button { button, down })
    }

    pub fn key(&mut self, usage: u32, down: bool) -> Verdict {
        if down {
            self.keys.insert(usage);
        } else if !self.keys.remove(&usage) {
            // Pressed before capture began, so this computer still waits for the release.
            return Verdict::Pass;
        }
        self.give(Event::Key { usage, down })
    }
}
