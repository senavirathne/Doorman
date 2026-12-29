//! Passes on the connections of the apps, and decides about them.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::iter;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::spawn_blocking;
use tokio::time::timeout_at;

use super::apps::Look;
use super::calls::Calls;
use super::network;
use super::pings::Pings;
use super::ways::Ways;
use super::wintun::Adapter;
use crate::doorman::requested_host::requested_host;
use crate::doorman::throttle::{Pace, Throttles};
use crate::log;
use crate::packet::{Ends, Packet, Protocol};
use crate::ping::Ping;
use crate::redirect::Redirect;
use crate::rules::{self, Rules};
use crate::{Hostname, SpeedLimit};

/// On these ports, apps speak first, and say which site they want.
const SITES: [u16; 4] = [80, 443, 8080, 8443];
const LONGEST_SILENCE: Duration = Duration::from_millis(500);

pub(crate) struct Relay {
    pub adapter: Arc<Adapter>,
    pub ways: Arc<Ways>,
    pub calls: Calls,
    pub pings: Pings,
    /// For IPv4 and IPv6.
    pub redirects: Vec<Redirect>,
    pub rules: Rules,
    pub throttles: Mutex<Throttles>,
    /// The program of each new connection, as Windows' filter has reported it, and when.
    pub reported: Mutex<HashMap<Ends, (String, Instant)>>,
    /// New connections that the listener hasn't got yet.
    pub begun: Mutex<HashMap<Ends, Beginning>>,
    /// First packets on their way to `welcome`, and when they came.
    pub newcomers: Sender<(Instant, Vec<u8>)>,
}

/// What `welcome` knows about a new connection.
pub(crate) struct Beginning {
    /// The path of the program. None if Windows doesn't say.
    app: Option<String>,
    /// When its first packet came.
    start: Instant,
    /// How long it took to find the program.
    search: Duration,
}

/// How a connection has done, for the log.
#[derive(Default)]
struct Record {
    connected: OnceLock<Duration>,
    answered: OnceLock<Duration>,
    to_server: Direction,
    to_app: Direction,
    story: OnceLock<String>,
}

#[derive(Default)]
struct Direction {
    bytes: AtomicU64,
    /// So many milliseconds Doorman had to wait at most until it got something, and until the other side took it.
    longest_silence: AtomicU64,
    longest_wait: AtomicU64,
}

impl Direction {
    fn passed(&self, bytes: usize) {
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let [silence, wait] = [&self.longest_silence, &self.longest_wait].map(|it| it.load(Ordering::Relaxed));
        write!(to, "waited {silence} ms for data and {wait} ms to pass it on")
    }
}

impl Relay {
    /// Handles the packets of the adapter until it stops.
    pub fn pass_packets(&self) -> io::Result<()> {
        while let Some(mut bytes) = self.adapter.receive()? {
            let Some(mut packet) = Packet::read(&mut bytes) else {
                if let Some(ping) = Ping::read(&bytes) {
                    self.pings.pass_on(ping);
                }
                continue;
            };
            let ends = packet.ends();
            if ends.destination.ip().is_multicast() {
                continue; // Windows sends these through all adapters
            }
            if self.redirect(ends.source.is_ipv4()).is_for_nobody(ends) {
                continue; // Doorman only wants to know whether it can send this
            }
            let is_new = match packet.protocol() {
                Protocol::Tcp => packet.is_first(),
                Protocol::Udp => !self.calls.send(ends, packet.payload()),
            };
            if is_new {
                let _ = self.newcomers.send((Instant::now(), packet.bytes().to_vec())); // it only fails when Doorman ends
            } else if packet.protocol() == Protocol::Tcp {
                self.redirect_packet(&mut packet);
            }
        }
        Ok(())
    }

    /// Finds out which app begins a connection, and only then lets it begin. The app waits for the answer in the meantime,
    /// so even one that quits right after is still there.
    pub fn welcome(&self, newcomers: Receiver<(Instant, Vec<u8>)>) {
        while let Ok(first) = newcomers.recv() {
            // For a web page, many come at once.
            let waiting: Vec<(Instant, Vec<u8>)> = iter::once(first).chain(newcomers.try_iter()).collect();
            let look = Look::default();
            for (start, mut bytes) in waiting {
                let mut packet = Packet::read(&mut bytes).expect("this has been a packet before");
                let ends = packet.ends();
                match packet.protocol() {
                    Protocol::Tcp => {
                        if !self.begun.lock().unwrap().contains_key(&ends) {
                            let app = look.app_with(Protocol::Tcp, ends);
                            if self.ways.leaves_alone(app.as_deref(), ends.destination) {
                                continue;
                            }
                            let beginning = Beginning { app, start, search: start.elapsed() };
                            self.begun.lock().unwrap().insert(ends, beginning);
                        }
                        self.redirect_packet(&mut packet);
                    }
                    Protocol::Udp => self.calls.pass_on(ends, packet.payload(), &look),
                }
            }
        }
    }

    fn redirect_packet(&self, packet: &mut Packet) {
        let ends = packet.ends();
        if let Some(ends) = self.redirect(ends.source.is_ipv4()).new_ends(ends, packet.is_first(), Instant::now()) {
            packet.readdress(ends);
            self.adapter.send(packet.bytes().len(), |room| room.copy_from_slice(packet.bytes()));
        }
    }

    fn redirect(&self, is_ipv4: bool) -> &Redirect {
        &self.redirects[usize::from(!is_ipv4)]
    }

    pub async fn accept(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((app, other_end)) => {
                    let relay = self.clone();
                    tokio::spawn(async move {
                        let redirect = relay.redirect(other_end.is_ipv4());
                        if let Some(ends) = redirect.original(other_end) {
                            relay.pass(app, ends, || redirect.end(other_end)).await;
                        }
                    });
                }
                Err(error) => log!("problem\tcan’t accept a connection: {error}"),
            }
        }
    }

    async fn pass(&self, mut app: TcpStream, ends: Ends, after: impl FnOnce()) {
        let Some(Beginning { app: path, start, search }) = self.begun.lock().unwrap().remove(&ends) else { return };
        let accepted = start.elapsed();
        let mut first = Vec::new();
        let is_for_site = SITES.contains(&ends.destination.port());
        let site = if is_for_site { rules::known(site(&mut app, &mut first).await) } else { None };
        let named = start.elapsed();
        let record = Record::default();
        let result = if is_for_site && self.rules.blocks(site.as_ref()) {
            Err("blocked".to_string())
        } else {
            let limits = self.rules.limits_for(path.as_deref(), site.as_ref());
            let length = first.len();
            let connecting = async {
                let server = self.connect(ends.destination, first).await?;
                record.to_server.passed(length);
                let _ = record.connected.set(start.elapsed());
                Ok(server)
            };
            let on_answer = || {
                let _ = record.answered.set(start.elapsed());
            };
            let result = self.pass_on(&mut app, connecting, &limits, &record, on_answer).await;
            result.map_err(|error| format!("ended: {error}"))
        };
        if result.is_err() {
            let _ = SockRef::from(&app).set_linger(Some(Duration::ZERO)); // the app notices it at once
        }
        drop(app);
        after();
        let result = result.map_or_else(|reason| reason, |()| "allowed".to_string());
        let time = start.elapsed();
        let reported = self.report(&ends).await;
        log!(
            "tcp\t{}\t{}\t{}\t{}\t{result}\t{}\t{}\t{} ms\t{}\tapp {:.1}, accepted {:.1}, site {:.1}, connected {:.1}, answered {:.1} ms\t{}\tfrom port {}",
            path.as_deref().unwrap_or("?"),
            reported.as_ref().map_or("?", |(app, _)| app),
            site.as_ref().map_or("?".to_string(), Hostname::to_string),
            ends.destination,
            record.to_server.bytes.load(Ordering::Relaxed),
            record.to_app.bytes.load(Ordering::Relaxed),
            time.as_millis(),
            reported.as_ref().map_or("no report".into(), |(_, at)| {
                format!("reported after {} ms", at.saturating_duration_since(start).as_millis())
            }),
            search.as_secs_f64() * 1e3,
            accepted.as_secs_f64() * 1e3,
            named.as_secs_f64() * 1e3,
            record.connected.get().copied().unwrap_or_default().as_secs_f64() * 1e3,
            record.answered.get().copied().unwrap_or_default().as_secs_f64() * 1e3,
            record.story.get().map_or("", String::as_str),
            ends.source.port(),
        );
    }

    /// What Windows' filter has reported. It can take a while, so this is only for the log.
    async fn report(&self, ends: &Ends) -> Option<(String, Instant)> {
        const LONGEST: Duration = Duration::from_secs(5);
        let end = Instant::now() + LONGEST;
        loop {
            let report = self.reported.lock().unwrap().remove(ends);
            if report.is_some() || Instant::now() > end {
                return report;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn pass_on(
        &self,
        app: &mut TcpStream,
        server: impl Future<Output = io::Result<TcpStream>>,
        limits: &[&SpeedLimit],
        record: &Record,
        on_answer: impl FnOnce(),
    ) -> io::Result<()> {
        let mut server = server.await?;
        app.set_nodelay(true)?;

        let pace = Pace::default();
        pace.set(limits.iter().map(|limit| self.throttles.lock().unwrap().get(limit)).collect());
        let ((from_app, to_app), (from_server, to_server)) = (app.split(), server.split());
        let result = tokio::try_join!(
            copy(from_app, to_server, &pace, &record.to_server, || ()),
            copy(from_server, to_app, &pace, &record.to_app, on_answer),
        );
        let (to_app, to_server) = (network::story(app), network::story(&server));
        let _ = record
            .story
            .set(format!("to the app: {}, {to_app}; to the server: {}, {to_server}", record.to_app, record.to_server));
        result.map(|_| ())
    }

    /// Connects, and sends what the app has already said.
    async fn connect(&self, server: SocketAddr, first: Vec<u8>) -> io::Result<TcpStream> {
        let server = self.ways.instead_of(server).unwrap_or(server);
        let way = self.ways.to(server).ok_or(io::ErrorKind::NetworkUnreachable)?;
        // On a thread of its own, because with tokio, both of these can lose a tick of Windows' clock.
        let connecting = spawn_blocking(move || network::connect(server, way, &first));
        let connection = connecting.await.expect("no part of this panics")?;
        connection.set_nonblocking(true)?;
        TcpStream::from_std(connection)
    }
}

/// The site that an app asks for in its first bytes.
async fn site(app: &mut TcpStream, first: &mut Vec<u8>) -> Option<Hostname> {
    const MOST: usize = 64 << 10;
    let end = tokio::time::Instant::now() + LONGEST_SILENCE;
    while first.len() < MOST {
        match timeout_at(end, app.read_buf(first)).await {
            Ok(Ok(length)) if length > 0 => {
                if let Ok(site) = requested_host(first) {
                    return site;
                }
            }
            _ => return None,
        }
    }
    None
}

async fn copy(
    mut from: ReadHalf<'_>,
    mut to: WriteHalf<'_>,
    pace: &Pace,
    direction: &Direction,
    on_first: impl FnOnce(),
) -> io::Result<()> {
    const MOST: usize = 256 << 10;
    let mut block = vec![0; 16 << 10];
    let mut on_first = Some(on_first);
    loop {
        let room = pace.portion().min(block.len());
        let start = Instant::now();
        let length = from.read(&mut block[..room]).await?;
        if let Some(on_first) = on_first.take() {
            on_first();
        } else {
            direction.longest_silence.fetch_max(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        if length == 0 {
            return to.shutdown().await;
        }
        pace.pass(length).await;
        let start = Instant::now();
        to.write_all(&block[..length]).await?;
        direction.longest_wait.fetch_max(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        direction.passed(length);
        if length == block.len() && length < MOST {
            block = vec![0; length * 2]; // most connections never need so much
        }
    }
}

/// An address of any adapter of this family.
pub fn any(is_ipv4: bool) -> IpAddr {
    if is_ipv4 { [0u8; 4].into() } else { [0u16; 8].into() }
}
