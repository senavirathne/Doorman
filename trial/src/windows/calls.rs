//! Passes on UDP, such as calls, games and the questions for the addresses of sites.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use socket2::SockRef;
use tokio::net::UdpSocket;
use tokio::runtime::Handle;
use tokio::time::timeout;

use super::apps::Look;
use super::ways::Ways;
use super::wintun::Adapter;
use super::{network, relay};
use crate::doorman::quic::refuse_quic;
use crate::log;
use crate::name_servers::QUESTIONS;
use crate::packet::{self, Ends, Protocol};

const QUIC: u16 = 443;
/// After that, nobody waits for the answer to a question any more.
const LONGEST_WAIT: Duration = Duration::from_secs(5);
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
    /// Set if somebody else answers for this destination: the refuser of QUIC, or the DNS server of a new network.
    instead_of: Option<SocketAddr>,
}

struct Call {
    socket: UdpSocket,
    app: Option<String>,
    first_server: SocketAddr,
    is_refused: bool,
    begin: Instant,
    /// The last question for the address of a site.
    question: Mutex<Vec<u8>>,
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

    /// Passes on what an app sends. If this is the first of it, a call begins.
    pub fn pass_on(&self, ends: Ends, payload: &[u8], look: &Look) {
        if !self.send(ends, payload) {
            self.begin(ends, look);
            self.send(ends, payload);
        }
    }

    /// Returns false if this call hasn't begun yet.
    pub fn send(&self, ends: Ends, payload: &[u8]) -> bool {
        let stand_in = self.stand_in(ends.destination);
        let key = Key { app: ends.source, instead_of: stand_in.map(|_| ends.destination) };
        let Some(call) = self.open.lock().unwrap().get(&key).cloned() else { return false };
        if ends.destination.port() == QUESTIONS {
            *call.question.lock().unwrap() = payload.to_vec();
        }
        // If there is no room for it, it is lost, as on any network.
        match SockRef::from(&call.socket).send_to(payload, &stand_in.unwrap_or(ends.destination).into()) {
            Ok(_) => call.sent.fetch_add(payload.len() as u64, Ordering::Relaxed),
            Err(_) => self.refused.fetch_add(1, Ordering::Relaxed),
        };
        true
    }

    /// After a change of network, the calls leave through the new one. A question that nobody has answered is asked again.
    pub fn move_over(&self) {
        let open: Vec<(Key, Arc<Call>)> =
            self.open.lock().unwrap().iter().map(|(key, call)| (*key, call.clone())).collect();
        for (key, call) in open.into_iter().filter(|(_, call)| !call.is_refused) {
            let server = call.first_server;
            if let Some(way) = self.ways.to(server) {
                let _ = network::use_interface(&call.socket, server.is_ipv4(), way); // if not, this call is lost
            }
            let is_open = call.received.load(Ordering::Relaxed) == 0 && call.begin.elapsed() < LONGEST_WAIT;
            let question = call.question.lock().unwrap().clone();
            if is_open && !question.is_empty() {
                let ends = Ends { source: key.app, destination: key.instead_of.unwrap_or(server) };
                self.pass_on(ends, &question, &Look::default());
            }
        }
    }

    /// Who gets what an app sends there, if not the destination itself.
    fn stand_in(&self, destination: SocketAddr) -> Option<SocketAddr> {
        match self.refuser {
            Some(refuser) if destination.port() == QUIC => Some(refuser),
            _ => self.ways.instead_of(destination),
        }
    }

    pub fn report_open(&self) {
        for (key, call) in self.open.lock().unwrap().iter() {
            call.report(key.app.port());
        }
    }

    /// How many packets Windows didn't take. They are lost.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    fn begin(&self, ends: Ends, look: &Look) {
        if let Err(error) = self.try_to_begin(ends, look) {
            log!("problem\tcan’t pass on UDP to {}: {error}", ends.destination);
        }
    }

    fn try_to_begin(&self, ends: Ends, look: &Look) -> io::Result<()> {
        let app = look.app_with(Protocol::Udp, ends);
        if self.ways.leaves_alone(app.as_deref(), ends.destination) {
            return Ok(());
        }
        let stand_in = self.stand_in(ends.destination);
        let server = stand_in.unwrap_or(ends.destination);
        let is_refused = self.refuser == Some(server);
        let _inside = self.runtime.enter();
        let socket = std::net::UdpSocket::bind((relay::any(server.is_ipv4()), 0))?;
        if !is_refused {
            let way = self.ways.to(server).ok_or(io::ErrorKind::NetworkUnreachable)?;
            network::use_interface(&socket, server.is_ipv4(), way)?;
        }
        socket.set_nonblocking(true)?;
        let call = Arc::new(Call {
            socket: UdpSocket::from_std(socket)?,
            app,
            first_server: if is_refused { ends.destination } else { server },
            is_refused,
            begin: Instant::now(),
            question: Mutex::default(),
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
        });
        let key = Key { app: ends.source, instead_of: stand_in.map(|_| ends.destination) };
        self.open.lock().unwrap().insert(key, call.clone());
        let (adapter, open) = (self.adapter.clone(), self.open.clone());
        self.runtime.spawn(async move {
            call.receive(&adapter, key).await;
            open.lock().unwrap().remove(&key);
            call.report(key.app.port());
        });
        Ok(())
    }
}

impl Call {
    fn report(&self, port: u16) {
        log!(
            "udp\t{}\t{}\t{}\t{}\t{}\tfrom port {port}",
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
                    let ends = Ends { source: key.instead_of.unwrap_or(from), destination: key.app };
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
