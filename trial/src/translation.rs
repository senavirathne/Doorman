//! Keeps the connections apart that Doorman's listener gets: each comes from a port of its own.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::packet::Ends;

/// Windows remembers the port of a closed connection for up to four minutes.
const REST: Duration = Duration::from_secs(300);

/// The ends are those that the app sees.
#[derive(Default)]
pub struct Translation {
    ports: HashMap<Ends, u16>,
    connections: HashMap<u16, Connection>,
    latest: u16,
}

struct Connection {
    ends: Ends,
    ended: Option<Instant>,
}

impl Translation {
    /// For the first packet of a connection. None if no port is free.
    pub fn begin(&mut self, ends: Ends, now: Instant) -> Option<u16> {
        if let Some(&port) = self.ports.get(&ends)
            && self.connections[&port].ended.is_none()
        {
            return Some(port);
        }
        let port = (1..=u16::MAX).map(|step| self.latest.wrapping_add(step)).find(|&port| self.is_free(port, now))?;
        self.latest = port;
        if let Some(old) = self.connections.insert(port, Connection { ends, ended: None })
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
        if let Some(connection) = self.connections.get_mut(&port) {
            connection.ended.get_or_insert(now);
        }
    }

    fn is_free(&self, port: u16, now: Instant) -> bool {
        let has_rested = |ended: Instant| now.saturating_duration_since(ended) >= REST;
        port != 0 && self.connections.get(&port).is_none_or(|connection| connection.ended.is_some_and(has_rested))
    }
}
