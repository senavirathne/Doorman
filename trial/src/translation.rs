//! Keeps the connections apart that Doorman's listener gets: each comes from a port of its own.

use std::collections::{HashMap, VecDeque};
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use crate::packet::Ends;

/// Windows remembers the port of a closed connection for up to four minutes.
const REST: Duration = Duration::from_secs(300);
/// Windows looks into connections from some of the lower ones, because their numbers have a meaning.
const PORTS: RangeInclusive<u16> = 10_000..=u16::MAX;

/// The ends are those that the app sees.
pub struct Translation {
    ports: HashMap<Ends, u16>,
    connections: HashMap<u16, Connection>,
    unused: RangeInclusive<u16>,
    /// The ports of closed connections, and when these have ended.
    resting: VecDeque<(Instant, u16)>,
}

struct Connection {
    ends: Ends,
    is_open: bool,
}

impl Default for Translation {
    fn default() -> Self {
        Self { ports: HashMap::new(), connections: HashMap::new(), unused: PORTS, resting: VecDeque::new() }
    }
}

impl Translation {
    /// For the first packet of a connection. None if no port is free.
    pub fn begin(&mut self, ends: Ends, now: Instant) -> Option<u16> {
        if let Some(&port) = self.ports.get(&ends)
            && self.connections[&port].is_open
        {
            return Some(port);
        }
        let has_rested = |(ended, _): &mut (Instant, u16)| now.saturating_duration_since(*ended) >= REST;
        let port = self.unused.next().or_else(|| Some(self.resting.pop_front_if(has_rested)?.1))?;
        if let Some(old) = self.connections.insert(port, Connection { ends, is_open: true })
            && self.ports.get(&old.ends) == Some(&port)
        {
            self.ports.remove(&old.ends);
        }
        self.ports.insert(ends, port);
        Some(port)
    }

    pub fn port_of(&self, ends: Ends) -> Option<u16> {
        self.ports.get(&ends).copied()
    }

    pub fn ends_of(&self, port: u16) -> Option<Ends> {
        self.connections.get(&port).map(|connection| connection.ends)
    }

    pub fn end(&mut self, port: u16, now: Instant) {
        if let Some(connection) = self.connections.get_mut(&port).filter(|connection| connection.is_open) {
            connection.is_open = false;
            self.resting.push_back((now, port));
        }
    }
}
