//! The latest connections and what happened to them. The firewall keeps them and writes them, one on each
//! line, to whoever connects to a local socket. The menu bar app reads them there.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use crate::Rule;

/// Where the menu bar app finds the firewall.
pub const RECENT_SOCKET: &str = "/var/run/doorman.sock";

const LIMIT: usize = 30;

/// Reads the latest connections from a running firewall, newest first. Each comes as the rule that would
/// decide it the same way again, such as `block /usr/bin/curl example.com:443`.
pub fn recent_connections(socket: impl AsRef<Path>) -> io::Result<Vec<Rule>> {
    let mut firewall = UnixStream::connect(socket)?;
    // macOS refuses this once the firewall has answered and hung up, but then there is nothing to wait for.
    let _ = firewall.set_read_timeout(Some(Duration::from_secs(1)));
    let mut text = String::new();
    firewall.read_to_string(&mut text)?;
    let rules = text.lines().map(str::parse).collect::<Result<_, _>>();
    rules.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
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
}

impl fmt::Display for Recent {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.iter().try_for_each(|rule| writeln!(formatter, "{rule}"))
    }
}
