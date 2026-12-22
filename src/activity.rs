//! What the apps have done: their latest connections, and how much data they used. The firewall writes it to
//! whoever connects to a local socket, one item on each line, and the menu bar app reads it there.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use crate::{DataUse, Invalid, Rule};

/// Where the menu bar app finds the firewall.
pub const ACTIVITY_SOCKET: &str = "/var/run/doorman.sock";

const LIMIT: usize = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// The latest connections, newest first. Each comes as the rule that would decide it the same way again,
    /// such as `block /usr/bin/curl example.com:443`.
    pub recent: Vec<Rule>,
    /// The apps that have used data this month.
    pub data: Vec<DataUse>,
}

impl Activity {
    /// Asks a running firewall.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Self> {
        let mut firewall = UnixStream::connect(socket)?;
        // macOS refuses this once the firewall has answered and hung up, but then there is nothing to wait for.
        let _ = firewall.set_read_timeout(Some(Duration::from_secs(1)));
        let mut text = String::new();
        firewall.read_to_string(&mut text)?;
        text.parse().map_err(|error: Invalid| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

impl FromStr for Activity {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut activity = Self::default();
        for line in text.lines() {
            match line.strip_prefix("used ") {
                Some(data) => activity.data.push(data.parse()?),
                None => activity.recent.push(line.parse()?),
            }
        }
        Ok(activity)
    }
}

impl fmt::Display for Activity {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.recent.iter().try_for_each(|rule| writeln!(formatter, "{rule}"))?;
        self.data.iter().try_for_each(|data| writeln!(formatter, "used {data}"))
    }
}

/// One entry for each app and destination, newest first.
#[derive(Default)]
pub(crate) struct Recent(VecDeque<Rule>);

impl Recent {
    pub(crate) fn add(&mut self, new: Rule) {
        self.0.retain(|old| old.app != new.app || old.destination != new.destination);
        self.0.push_front(new);
        self.0.truncate(LIMIT);
    }

    pub(crate) fn list(&self) -> Vec<Rule> {
        self.0.iter().cloned().collect()
    }
}
