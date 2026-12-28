//! The servers that Windows asks for the addresses of sites.

use std::net::{IpAddr, SocketAddr};

const QUESTIONS: u16 = 53;

#[derive(Debug, Default)]
pub struct NameServers {
    /// Those of the network that is used now.
    now: Vec<IpAddr>,
    /// Those of the networks before.
    before: Vec<IpAddr>,
}

impl NameServers {
    pub fn now(&self) -> &[IpAddr] {
        &self.now
    }

    /// Returns whether these are other servers. None at all only means that Windows doesn't know them yet.
    pub fn change(&mut self, now: Vec<IpAddr>) -> bool {
        if now.is_empty() || now == self.now {
            return false;
        }
        let before = std::mem::replace(&mut self.now, now);
        self.before.extend(before);
        self.before.sort();
        self.before.dedup();
        true
    }

    /// Whom to ask instead of this server, if it was one of a network before.
    pub fn instead_of(&self, server: SocketAddr) -> Option<SocketAddr> {
        let address = server.ip();
        let is_old = !self.now.contains(&address) && self.before.contains(&address);
        let new = self.now.first().filter(|_| is_old && server.port() == QUESTIONS)?;
        Some(SocketAddr::new(*new, QUESTIONS))
    }
}
