//! Passes on UDP, such as calls, games and the questions for the addresses of sites.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use socket2::SockRef;
use tokio::net::UdpSocket;
use tokio::runtime::Handle;
use tokio::time::timeout;

use super::ways::Ways;
use super::wintun::Adapter;
use super::{apps, network, relay};
use crate::doorman::quic::refuse_quic;
use crate::log;
use crate::packet::{self, Ends, Packet, Protocol};

const QUIC: u16 = 443;
/// After such a silence, a call is over.
const LONGEST_SILENCE: Duration = Duration::from_secs(120);

pub struct Calls {
    adapter: Arc<Adapter>,
    ways: Arc<Ways>,
    runtime: Handle,
    /// Refuses QUIC, so that apps use TCP instead, where Doorman sees the site. None to pass it on like the rest.
    refuser: Option<SocketAddr>,
    open: Arc<Mutex<HashMap<Key, Arc<Call>>>>,
    refused: AtomicU64,
}

/// One socket of an app has one call, whomever it sends to. So others can reach it as they would without Doorman.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    app: SocketAddr,
    /// Set if this is QUIC, which goes to the refuser.
    refused: Option<SocketAddr>,
}

struct Call {
    socket: UdpSocket,
    app: Option<String>,
    first_server: SocketAddr,
    is_refused: bool,
    sent: AtomicU64,
    received: AtomicU64,
}

impl Calls {
    pub fn new(adapter: Arc<Adapter>, ways: Arc<Ways>, runtime: Handle, refuses_quic: bool) -> io::Result<Self> {
        let refuser = if refuses_quic {
            let _inside = runtime.enter();
            let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
            socket.set_nonblocking(true)?;
            let address = socket.local_addr()?;
            runtime.spawn(refuse_quic(UdpSocket::from_std(socket)?));
            Some(address)
        } else {
            None
        };
        Ok(Self { adapter, ways, runtime, refuser, open: Arc::default(), refused: AtomicU64::new(0) })
    }

    /// Returns false if this call hasn't begun yet.
    pub fn send(&self, packet: &Packet) -> bool {
        let ends = packet.ends();
        let key = self.key(ends);
        let Some(call) = self.open.lock().unwrap().get(&key).cloned() else { return false };
        let to = if key.refused.is_some() { self.refuser.expect("it refuses this") } else { ends.destination };
        // If there is no room for it, it is lost, as on any network.
        match SockRef::from(&call.socket).send_to(packet.payload(), &to.into()) {
            Ok(_) => call.sent.fetch_add(packet.payload().len() as u64, Ordering::Relaxed),
            Err(_) => self.refused.fetch_add(1, Ordering::Relaxed),
        };
        true
    }

    pub fn report_open(&self) {
        for call in self.open.lock().unwrap().values() {
            call.report();
        }
    }

    /// How many packets Windows didn't take. They are lost.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    pub fn begin(&self, ends: Ends) {
        if let Err(error) = self.try_to_begin(ends) {
            log!("problem\tcan’t pass on UDP to {}: {error}", ends.destination);
        }
    }

    fn try_to_begin(&self, ends: Ends) -> io::Result<()> {
        let key = self.key(ends);
        let is_ipv4 = ends.source.is_ipv4() || key.refused.is_some();
        let _inside = self.runtime.enter();
        let socket = std::net::UdpSocket::bind((relay::any(is_ipv4), 0))?;
        if key.refused.is_none() {
            let way = self.ways.to(ends.destination.ip()).ok_or(io::ErrorKind::NetworkUnreachable)?;
            network::use_interface(&socket, is_ipv4, way)?;
        }
        socket.set_nonblocking(true)?;
        let call = Arc::new(Call {
            socket: UdpSocket::from_std(socket)?,
            app: apps::app_with(Protocol::Udp, ends),
            first_server: ends.destination,
            is_refused: key.refused.is_some(),
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
        });
        self.open.lock().unwrap().insert(key, call.clone());
        let (adapter, open) = (self.adapter.clone(), self.open.clone());
        self.runtime.spawn(async move {
            call.receive(&adapter, key).await;
            open.lock().unwrap().remove(&key);
            call.report();
        });
        Ok(())
    }

    fn key(&self, ends: Ends) -> Key {
        let is_refused = ends.destination.port() == QUIC && self.refuser.is_some();
        Key { app: ends.source, refused: is_refused.then_some(ends.destination) }
    }
}

impl Call {
    fn report(&self) {
        log!(
            "udp\t{}\t{}\t{}\t{}\t{}",
            self.app.as_deref().unwrap_or("?"),
            self.first_server,
            if self.is_refused { "refused" } else { "allowed" },
            self.sent.load(Ordering::Relaxed),
            self.received.load(Ordering::Relaxed),
        );
    }

    /// Hands the answers to the app.
    async fn receive(&self, adapter: &Adapter, key: Key) {
        let mut block = vec![0; 64 << 10];
        let mut sent = 0;
        loop {
            match timeout(LONGEST_SILENCE, self.socket.recv_from(&mut block)).await {
                Ok(Ok((length, from))) => {
                    let ends = Ends { source: key.refused.unwrap_or(from), destination: key.app };
                    let payload = &block[..length];
                    adapter.send(packet::udp_length(ends, length), |room| packet::write_udp(room, ends, payload));
                    self.received.fetch_add(length as u64, Ordering::Relaxed);
                }
                Ok(Err(_)) => (), // Windows tells about each packet that nobody has taken
                Err(_) => {
                    let before = std::mem::replace(&mut sent, self.sent.load(Ordering::Relaxed));
                    if sent == before {
                        return;
                    }
                }
            }
        }
    }
}
