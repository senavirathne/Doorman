//! The servers that Windows asks for the addresses of sites.

use std::net::{IpAddr, SocketAddr};

pub const QUESTIONS: u16 = 53;

#[derive(Debug, Default)]
pub struct NameServers {
    /// Those of the adapter that is the way to the internet.
    now: Vec<SocketAddr>,
    /// Those of all adapters. Windows asks them, too.
    present: Vec<IpAddr>,
    /// Those of adapters and networks that are gone.
    gone: Vec<IpAddr>,
}

impl NameServers {
    pub fn now(&self) -> &[SocketAddr] {
        &self.now
    }

    pub fn present(&self) -> &[IpAddr] {
        &self.present
    }

    /// If there are none now, Windows only doesn't know them yet. Those that only count on their own cable are the last
    /// choice: they are often out of reach.
    pub fn change(&mut self, mut now: Vec<SocketAddr>, all: &[SocketAddr]) {
        if now.is_empty() {
            return;
        }
        if !now.iter().all(is_for_one_cable) {
            now.retain(|server| !is_for_one_cable(server));
        }
        self.gone.append(&mut self.present);
        self.now = now;
        for address in all.iter().map(SocketAddr::ip) {
            if !self.present.contains(&address) {
                self.present.push(address);
            }
        }
        self.gone.sort();
        self.gone.dedup();
        self.gone.retain(|address| !self.present.contains(address));
    }

    /// Whom to ask instead of this server. None if it is the right one.
    pub fn instead_of(&self, server: SocketAddr) -> Option<SocketAddr> {
        if server.port() != QUESTIONS {
            return None;
        }
        // An address that only counts on one cable has the number of its adapter here.
        if let Some(known) = self.now.iter().find(|known| known.ip() == server.ip()) {
            return (*known != server).then_some(*known);
        }
        let is_out_of_reach = is_for_one_cable(&server) || self.gone.contains(&server.ip());
        self.now.first().filter(|_| is_out_of_reach).copied()
    }
}

fn is_for_one_cable(server: &SocketAddr) -> bool {
    matches!(server.ip(), IpAddr::V6(address) if address.is_unicast_link_local())
}
