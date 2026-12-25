//! The time that this Mac stays on one network, such as from connecting a dongle until disconnecting it.

use crate::{Moment, WayOut};

/// How many looks in a row have to find no network until it counts as gone. macOS can take it away for a moment.
const LOOKS: u8 = 3;

#[derive(Default)]
pub(crate) struct Session {
    /// None if there was no network yet.
    pub(crate) start: Option<Moment>,
    way_out: Option<WayOut>,
    misses: u8,
}

impl Session {
    /// Takes a look at the network, once a second. Says whether another session has begun.
    pub(crate) fn follow(&mut self, way_out: Option<WayOut>, now: Moment) -> bool {
        if way_out.is_none() {
            self.misses = self.misses.saturating_add(1);
            if self.misses >= LOOKS {
                self.way_out = None;
            }
            return false;
        }
        self.misses = 0;
        let is_new = way_out != self.way_out;
        if is_new {
            (self.start, self.way_out) = (Some(now), way_out);
        }
        is_new
    }

    /// Begins another one on the same network. If there was no network yet, there is nothing to begin.
    pub(crate) fn restart(&mut self, now: Moment) {
        self.start = self.start.map(|_| now);
    }
}
