//! Brings the connections that pass an adapter to a listener on this PC, and its answers back to the apps.
//!
//! For that, the packets get other ends: they seem to come from a guest on the adapter's own network. So Windows itself
//! does all that belongs to TCP, on both sides.

use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::Instant;

use crate::packet::Ends;
use crate::routes::Prefix;
use crate::translation::Translation;

pub struct Redirect {
    listener: SocketAddr,
    /// Nobody has this address.
    guest: IpAddr,
    /// The smallest one that has both.
    network: Prefix,
    translation: Mutex<Translation>,
}

impl Redirect {
    pub fn new(listener: SocketAddr, guest: IpAddr) -> Self {
        Self { listener, guest, network: Prefix::of_two(guest), translation: Mutex::default() }
    }

    /// Where a packet has to go instead. None if it belongs to no connection that began here.
    pub fn new_ends(&self, ends: Ends, is_first: bool, now: Instant) -> Option<Ends> {
        let mut translation = self.translation.lock().unwrap();
        if self.is_answer(ends) {
            return translation.ends_of(ends.destination.port()).map(Ends::reversed);
        }
        let port = if is_first { translation.begin(ends, now) } else { translation.port_of(ends) }?;
        Some(Ends { source: SocketAddr::new(self.guest, port), destination: self.listener })
    }

    /// Whether the packet is for the adapter's own network, where nobody else is, and no answer of the listener. Windows looks
    /// for others there.
    pub fn is_for_nobody(&self, ends: Ends) -> bool {
        self.network.contains(ends.destination.ip()) && !self.is_answer(ends)
    }

    /// Whether the packet comes from the listener.
    pub fn is_answer(&self, ends: Ends) -> bool {
        ends.source == self.listener
    }

    /// Which connection the listener has got, given its other end.
    pub fn original(&self, other_end: SocketAddr) -> Option<Ends> {
        if other_end.ip() != self.guest {
            return None;
        }
        self.translation.lock().unwrap().ends_of(other_end.port())
    }

    pub fn end(&self, other_end: SocketAddr) {
        self.translation.lock().unwrap().end(other_end.port(), Instant::now());
    }
}
