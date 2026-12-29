//! Passes on UDP, such as calls, games and the questions for the addresses of sites.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use socket2::SockRef;
use tokio::net::UdpSocket;
use tokio::runtime::Handle;
use tokio::time::timeout;

use super::apps::{Look, Program};
use super::interfaces;
use super::network::any;
use super::ways::Ways;
use super::wintun::Adapter;
use crate::log;
use crate::log::problem;
use crate::name_servers::QUESTIONS;
use crate::packet::{self, Ends, Protocol};

const QUIC: u16 = 443;
/// After that, nobody waits for the answer to a question any more.
const LONGEST_WAIT: Duration = Duration::from_secs(5);
/// After such a silence, a call is over.
const LONGEST_SILENCE: Duration = Duration::from_secs(120);
/// An app can send to thousands of others from the same place. After such a silence, one of them doesn't count any more.
const PARTNER_SILENCE: Duration = Duration::from_secs(60);

pub struct Calls {
    adapter: Arc<Adapter>,
    ways: Arc<Ways>,
    runtime: Handle,
    /// Refuses QUIC, so that apps use TCP instead, where Doorman sees the site. None to pass it on like the rest.
    refuser: Option<SocketAddr>,
    open: Arc<Mutex<HashMap<Key, Arc<Call>>>>,
    /// Whether an app may not send or get this.
    stops: Arc<RwLock<Option<Box<Stops>>>>,
    /// So many packets Windows didn't take. They are lost.
    refused: AtomicU64,
}

type Stops = dyn Fn(Ends) -> bool + Send + Sync;

/// What an app exchanges with one address, such as in a call.
#[derive(Clone, Debug)]
pub struct Exchange {
    /// No other one ever has it.
    pub id: u64,
    /// None if Windows doesn't say who it is.
    pub app: Option<Program>,
    /// The app's comes first.
    pub ends: Ends,
    /// In both directions, with the headers of the packets.
    pub bytes: u64,
}

/// What has become of a packet from an app.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// It is on its way, as far as Doorman can tell.
    Passed,
    /// The app may not send this.
    Stopped,
    /// Its call hasn't begun yet.
    New,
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
    app: Option<Program>,
    first_server: SocketAddr,
    is_refused: bool,
    begin: Instant,
    /// The last question for the address of a site.
    question: Mutex<Vec<u8>>,
    sent: AtomicU64,
    received: AtomicU64,
    /// By their addresses, as the app sees them.
    partners: Mutex<HashMap<SocketAddr, Partner>>,
}

/// Whom an app exchanges something with.
struct Partner {
    id: u64,
    bytes: u64,
    last: Instant,
}

impl Calls {
    pub fn new(adapter: Arc<Adapter>, ways: Arc<Ways>, runtime: Handle, refuser: Option<SocketAddr>) -> Self {
        let (open, stops) = Default::default();
        Self { adapter, ways, runtime, refuser, open, stops, refused: AtomicU64::new(0) }
    }

    /// From now on, apps may not send or get what the function is true for. The app's end comes first, in both directions.
    pub fn stop(&self, stops: Option<Box<Stops>>) {
        *self.stops.write().unwrap() = stops;
    }

    /// What the apps exchange now. What Doorman refuses isn't there.
    pub fn list(&self) -> Vec<Exchange> {
        let open = self.open.lock().unwrap();
        let exchanges = open.iter().filter(|(_, call)| !call.is_refused).flat_map(|(key, call)| {
            let mut partners = call.partners.lock().unwrap();
            partners.retain(|_, partner| partner.last.elapsed() < PARTNER_SILENCE);
            let exchange = |(&destination, partner): (&SocketAddr, &Partner)| Exchange {
                id: partner.id,
                app: call.app.clone(),
                ends: Ends { source: key.app, destination },
                bytes: partner.bytes,
            };
            partners.iter().map(exchange).collect::<Vec<_>>()
        });
        exchanges.collect()
    }

    /// Passes on what an app sends. If this is the first of it, a call begins.
    pub fn pass_on(&self, ends: Ends, payload: &[u8], look: &Look) {
        if self.send(ends, payload) == Sent::New {
            self.begin(ends, look);
            self.send(ends, payload);
        }
    }

    pub fn send(&self, ends: Ends, payload: &[u8]) -> Sent {
        let stand_in = self.stand_in(ends.destination);
        let key = Key { app: ends.source, instead_of: stand_in.map(|_| ends.destination) };
        let Some(call) = self.open.lock().unwrap().get(&key).cloned() else { return Sent::New };
        if is_stopped(&self.stops, ends) {
            return Sent::Stopped;
        }
        call.note(ends, payload);
        if ends.destination.port() == QUESTIONS {
            *call.question.lock().unwrap() = payload.to_vec();
        }
        // If there is no room for it, it is lost, as on any network.
        match SockRef::from(&call.socket).send_to(payload, &stand_in.unwrap_or(ends.destination).into()) {
            Ok(_) => call.sent.fetch_add(payload.len() as u64, Ordering::Relaxed),
            Err(_) => self.refused.fetch_add(1, Ordering::Relaxed),
        };
        Sent::Passed
    }

    /// After a change of network, the calls leave through the new one. A question that nobody has answered is asked again.
    pub fn move_over(&self) {
        let open: Vec<(Key, Arc<Call>)> =
            self.open.lock().unwrap().iter().map(|(key, call)| (*key, call.clone())).collect();
        for (key, call) in open.into_iter().filter(|(_, call)| !call.is_refused) {
            let server = call.first_server;
            if let Some(way) = self.ways.to(server) {
                let _ = interfaces::use_interface(&call.socket, server.is_ipv4(), way); // if not, this call is lost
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

    /// Whether anybody still talks, for IPv4 and IPv6. A question to a name server is over with its answer.
    pub fn go_on(&self) -> [bool; 2] {
        const LONGEST_PAUSE: Duration = Duration::from_secs(20);
        let talks = |(server, partner): (&SocketAddr, &Partner)| {
            server.port() != QUESTIONS && partner.last.elapsed() < LONGEST_PAUSE
        };
        let open = self.open.lock().unwrap();
        let talking = open.iter().filter(|(_, call)| call.partners.lock().unwrap().iter().any(talks));
        let families: Vec<bool> = talking.map(|(key, _)| key.app.is_ipv4()).collect();
        [families.contains(&true), families.contains(&false)]
    }

    /// How many packets Windows didn't take. They are lost.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    fn begin(&self, ends: Ends, look: &Look) {
        if let Err(error) = self.try_to_begin(ends, look) {
            problem("can’t pass on UDP", format_args!("to {}: {error}", ends.destination));
        }
    }

    fn try_to_begin(&self, ends: Ends, look: &Look) -> io::Result<()> {
        let app = look.program_with(Protocol::Udp, ends);
        if self.ways.leaves_alone(app.as_ref(), ends.destination) {
            return Ok(());
        }
        let stand_in = self.stand_in(ends.destination);
        let server = stand_in.unwrap_or(ends.destination);
        let is_refused = self.refuser == Some(server);
        let _inside = self.runtime.enter();
        let socket = std::net::UdpSocket::bind((any(server.is_ipv4()), 0))?;
        if !is_refused {
            let way = self.ways.to(server).ok_or(io::ErrorKind::NetworkUnreachable)?;
            interfaces::use_interface(&socket, server.is_ipv4(), way)?;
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
            partners: Mutex::default(),
        });
        let key = Key { app: ends.source, instead_of: stand_in.map(|_| ends.destination) };
        self.open.lock().unwrap().insert(key, call.clone());
        let (adapter, open, stops) = (self.adapter.clone(), self.open.clone(), self.stops.clone());
        self.runtime.spawn(async move {
            call.receive(&adapter, key, &stops).await;
            open.lock().unwrap().remove(&key);
            call.report(key.app.port());
        });
        Ok(())
    }
}

fn is_stopped(stops: &RwLock<Option<Box<Stops>>>, ends: Ends) -> bool {
    stops.read().unwrap().as_ref().is_some_and(|stops| stops(ends))
}

impl Call {
    /// Counts a packet, in either direction. The app's end comes first.
    fn note(&self, ends: Ends, payload: &[u8]) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let new = || Partner { id: NEXT.fetch_add(1, Ordering::Relaxed), bytes: 0, last: Instant::now() };
        let mut partners = self.partners.lock().unwrap();
        let partner = partners.entry(ends.destination).or_insert_with(new);
        partner.bytes += packet::udp_length(ends, payload.len()) as u64;
        partner.last = Instant::now();
    }

    fn report(&self, port: u16) {
        log!(
            "udp\t{}\t{}\t{}\t{}\t{}\tfrom port {port}",
            self.app.as_ref().map_or("?", |app| &app.path),
            self.first_server,
            if self.is_refused { "refused" } else { "allowed" },
            self.sent.load(Ordering::Relaxed),
            self.received.load(Ordering::Relaxed),
        );
    }

    /// Hands the answers to the app.
    async fn receive(&self, adapter: &Adapter, key: Key, stops: &RwLock<Option<Box<Stops>>>) {
        let mut block = vec![0; 64 << 10];
        let mut sent = 0;
        loop {
            match timeout(LONGEST_SILENCE, self.socket.recv_from(&mut block)).await {
                Ok(Ok((length, from))) => {
                    let ends = Ends { source: key.instead_of.unwrap_or(from), destination: key.app };
                    let payload = &block[..length];
                    if is_stopped(stops, ends.reversed()) {
                        continue;
                    }
                    self.note(ends.reversed(), payload);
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
