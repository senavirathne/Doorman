//! Tells which TCP connections of an app serve a call. Calls use UDP. But where a network, or Doorman, lets none through,
//! apps such as WhatsApp go on with the same servers over TCP, as their messages do.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

use crate::{AppPath, Flow};

/// The port that is registered for STUN, with which a call finds its way, and for TURN, which relays it.
const STUN: u16 = 3478;

/// The servers that each app has used for calls.
#[derive(Default)]
pub(crate) struct CallServers(HashMap<AppPath, VecDeque<IpAddr>>);

impl CallServers {
    /// Of each app, the latest. A call has a few, and only a game that looks for others has very many.
    const MOST: usize = 100;

    /// Devices nearby don't count, because an app can also send them something else.
    pub(crate) fn note<'a>(&mut self, flows: impl Iterator<Item = (&'a AppPath, &'a Flow)>) {
        for (app, flow) in flows.filter(|(_, flow)| !flow.is_local()) {
            let (servers, server) = (self.0.entry(app.bundle()).or_default(), flow.remote.ip());
            if !servers.contains(&server) {
                servers.push_back(server);
                servers.drain(..servers.len().saturating_sub(Self::MOST));
            }
        }
    }

    /// Whether a TCP connection of an app that begins with these bytes serves a call.
    pub(crate) fn have(&self, app: &AppPath, address: SocketAddr, first_bytes: &[u8]) -> bool {
        let is_known = self.0.get(&app.bundle()).is_some_and(|servers| servers.contains(&address.ip()));
        is_known || address.port() == STUN || is_stun(first_bytes)
    }
}

/// Whether this is a message of STUN, on its own or behind its length, as RFC 4571 has it for TCP.
fn is_stun(bytes: &[u8]) -> bool {
    const MAGIC_COOKIE: &[u8] = &[0x21, 0x12, 0xa4, 0x42];
    [4, 6].iter().any(|&start| bytes.get(start..start + 4) == Some(MAGIC_COOKIE))
}
