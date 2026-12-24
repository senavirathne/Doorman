//! How long connections were open.

use crate::{Action, LoggedConnection};

/// When connections were open, each as its start and its end. They can overlap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenTimes(Vec<(i64, i64)>);

impl OpenTimes {
    /// A blocked connection was never open.
    pub(crate) fn add(&mut self, connection: &LoggedConnection) {
        if connection.action == Action::Allow {
            let start = connection.start.seconds();
            self.0.push((start, start.saturating_add_unsigned(connection.seconds)));
        }
    }

    pub(crate) fn extend(&mut self, others: &Self) {
        self.0.extend(&others.0);
    }

    /// How long at least one of them was open. None if none ever was.
    pub fn seconds(&self) -> Option<u64> {
        let mut times = self.0.clone();
        times.sort_unstable();
        let (mut end, mut seconds) = (times.first()?.0, 0);
        for (start, stop) in times {
            seconds += stop.saturating_sub(start.max(end)).max(0);
            end = end.max(stop);
        }
        Some(seconds.unsigned_abs())
    }
}
