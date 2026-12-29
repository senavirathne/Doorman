//! Leads what all apps send here, through an adapter that every new connection has to use.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, io, iter, thread};

use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::task::spawn_blocking;

use super::apps::Look;
use super::calls::Calls;
use super::copies::ChangeWatch;
use super::filter::{Filters, Watch, name_of};
use super::guard::{Access, Guard};
use super::interfaces;
use super::pings::Pings;
use super::stop::Stop;
use super::ways::Ways;
use super::wintun::{self, Adapter};
use crate::log;
use crate::packet::{Ends, Packet, Protocol};
use crate::ping::Ping;
use crate::redirect::Redirect;
use crate::routes::Prefix;

const ADAPTER: u128 = 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7e01;
/// In bytes, for packets that wait in the adapter.
const ROOM: u32 = 8 << 20;
/// The adapter's own addresses. The next one after each is the guest's.
const ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(10, 255, 77, 1)), IpAddr::V6(Ipv6Addr::new(0xfd6f, 0x1c0a, 0x527e, 0x77, 0, 0, 0, 1))];
/// Of the programs that Windows' filter has reported, until somebody asks for them.
const MOST_REPORTS: usize = 100_000;

#[derive(Clone, Debug, Default)]
pub struct Settings {
    /// Only what goes there passes Doorman, for tests next to other traffic. Everything does if this is empty.
    pub only: Vec<Prefix>,
    /// The programs of VPNs that make no route to their server themselves, such as WireGuard.
    pub vpns: Vec<String>,
    /// The paths of programs that may not use the network at all.
    pub blocked_apps: Vec<String>,
    /// The restrictions stay when Doorman ends in an unexpected way.
    pub is_strict: bool,
    /// Gets what apps send over QUIC, and refuses it. So they use TCP instead, where Doorman sees the site.
    pub quic_refuser: Option<SocketAddr>,
    pub mtu: u32,
}

/// The network of this PC, as long as it leads here.
pub struct Network {
    adapter: Arc<Adapter>,
    ways: Arc<Ways>,
    calls: Calls,
    pings: Pings,
    /// For IPv4 and IPv6.
    redirects: Vec<Redirect>,
    /// The program of each new connection, as Windows' filter has reported it, and when.
    reported: Mutex<HashMap<Ends, (String, Instant)>>,
    /// New connections that the listener hasn't got yet.
    begun: Mutex<HashMap<Ends, Opening>>,
    /// First packets on their way to `welcome`, and when they came.
    newcomers: Sender<(Instant, Vec<u8>)>,
}

/// A TCP connection that an app has opened.
pub struct Opening {
    pub ends: Ends,
    /// The path of the program. None if Windows doesn't say.
    pub app: Option<String>,
    /// When its first packet came.
    pub start: Instant,
    /// How long it took to find the program.
    pub search: Duration,
}

impl Network {
    /// Leads everything here until somebody sets `stop`. Each TCP connection of an app goes to `pass`, which passes it on, or
    /// not. Once that has ended, so has the connection.
    pub fn run<Passing>(
        settings: &Settings,
        runtime: &Handle,
        stop: &Stop,
        on_ready: impl FnOnce(),
        pass: impl Fn(Arc<Self>, TcpStream, Opening) -> Passing + Clone + Send + 'static,
    ) -> io::Result<()>
    where
        Passing: Future<Output = ()> + Send + 'static,
    {
        let start = Instant::now();
        Filters::take_place()?;
        let adapter = Arc::new(Adapter::create(&library()?, "Doorman", ADAPTER, ROOM)?);
        let version = adapter.driver_version();
        set_up(&adapter, ADDRESSES, settings.mtu)?;
        let ways = Arc::new(Ways::new(adapter.luid(), settings.only.clone(), settings.vpns.clone())?);
        let mut guard = Guard::new(settings, adapter.luid(), ADDRESSES[0]);
        ways.set_access(guard.update(&ways.others(), ways.name_servers(), ways.exits()?)?)?;

        let (listeners, redirects) = listen(runtime, ADDRESSES)?;
        let (newcomers, welcomed) = channel();
        let network = Arc::new(Self {
            adapter: adapter.clone(),
            ways: ways.clone(),
            calls: Calls::new(adapter.clone(), ways.clone(), runtime.clone(), settings.quic_refuser),
            pings: Pings { adapter: adapter.clone(), ways: ways.clone(), runtime: runtime.clone() },
            redirects,
            reported: Mutex::default(),
            begun: Mutex::default(),
            newcomers,
        });
        let watching = network.clone();
        let watch = Watch::new(move |decided| {
            if !decided.is_allowed
                && decided.ends.destination == nobody(ADDRESSES[0])
                && let Some(by) = decided.filter.and_then(|filter| name_of(filter).ok())
            {
                watching.ways.tell_who_blocks(&by);
            }
            let mut reported = watching.reported.lock().unwrap();
            if decided.is_allowed && ADDRESSES.contains(&decided.ends.source.ip()) && reported.len() < MOST_REPORTS {
                reported.insert(decided.ends, (decided.app, Instant::now()));
            }
        })?;
        let looking = ways.clone();
        let changes = ChangeWatch::new(move || looking.doubt())?;
        for listener in listeners {
            runtime.spawn(network.clone().accept(listener, pass.clone()));
        }

        let welcoming = network.clone();
        thread::spawn(move || welcoming.welcome(welcomed)); // it ends with this program
        // Leads apps here until somebody stops it.
        let lead = || {
            ways.update()?;
            if settings.only.is_empty() {
                ways.announce_names()?;
            }
            log!("ready\t{} ms\tWintun {version}", start.elapsed().as_millis());
            on_ready();
            ways.follow(stop.handle(), || {
                ways.set_access(guard.update(&ways.others(), ways.name_servers(), ways.exits()?)?)?;
                network.calls.move_over();
                Ok(())
            })?;
            // From here on, apps connect without Doorman. All the rest can take a while.
            guard.open()?;
            ways.set_access(Access::Aside)
        };
        thread::scope(|scope| {
            let packets = scope.spawn(|| network.pass_packets());
            let result = lead();
            stop.set();
            adapter.stop();
            packets.join().expect("no part of this panics").and(result)
        })?;
        drop((watch, changes));
        network.calls.report_open();
        log!(
            "stopped\t{} packets lost for want of room, {} of calls that Windows didn't take",
            adapter.refused(),
            network.calls.refused()
        );
        Ok(())
    }

    /// Connects to a server as if Doorman weren't there, and sends what the app has already said.
    pub async fn connect(&self, server: SocketAddr, first: Vec<u8>) -> io::Result<TcpStream> {
        let server = self.ways.instead_of(server).unwrap_or(server);
        let way = self.ways.to(server).ok_or(io::ErrorKind::NetworkUnreachable)?;
        // On a thread of its own, because with tokio, both of these can lose a tick of Windows' clock.
        let connecting = spawn_blocking(move || interfaces::connect(server, way, &first));
        let connection = connecting.await.expect("no part of this panics")?;
        connection.set_nonblocking(true)?;
        TcpStream::from_std(connection)
    }

    /// The program that Windows' filter has reported for a connection, and when. It can take more than a second, so this waits
    /// for up to five.
    pub async fn report(&self, ends: &Ends) -> Option<(String, Instant)> {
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

    /// Handles the packets of the adapter until it stops.
    fn pass_packets(&self) -> io::Result<()> {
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

    /// Finds out which app opens a connection, and only then lets it begin. The app waits for the answer in the meantime,
    /// so even one that quits right after is still there.
    fn welcome(&self, newcomers: Receiver<(Instant, Vec<u8>)>) {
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
                            let opening = Opening { ends, app, start, search: start.elapsed() };
                            self.begun.lock().unwrap().insert(ends, opening);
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

    async fn accept<Passing>(
        self: Arc<Self>,
        listener: TcpListener,
        pass: impl Fn(Arc<Self>, TcpStream, Opening) -> Passing + Clone + Send + 'static,
    ) where
        Passing: Future<Output = ()> + Send + 'static,
    {
        loop {
            match listener.accept().await {
                Ok((app, other_end)) => {
                    let redirect = self.redirect(other_end.is_ipv4());
                    let opening =
                        redirect.original(other_end).and_then(|ends| self.begun.lock().unwrap().remove(&ends));
                    let Some(opening) = opening else { continue };
                    let (network, passing) = (self.clone(), pass(self.clone(), app, opening));
                    tokio::spawn(async move {
                        passing.await;
                        network.redirect(other_end.is_ipv4()).end(other_end);
                    });
                }
                Err(error) => log!("problem\tcan’t accept a connection: {error}"),
            }
        }
    }
}

/// For when Doorman is uninstalled.
pub fn remove_driver() -> io::Result<()> {
    wintun::remove_driver(&library()?)
}

/// Next to this program, where only administrators can put it.
pub fn library() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("wintun.dll"))
}

/// Gives a new adapter its addresses, for IPv4 and IPv6.
pub fn set_up(adapter: &Adapter, addresses: [IpAddr; 2], mtu: u32) -> io::Result<()> {
    let networks = ["10.0.0.0/30", "fd00::/126"].map(|text| text.parse::<Prefix>().expect("these are prefixes"));
    interfaces::set_up(adapter.luid(), &networks, &addresses, mtu)
}

/// A listener for IPv4 and one for IPv6, on the adapter's own addresses.
pub fn listen(runtime: &Handle, addresses: [IpAddr; 2]) -> io::Result<(Vec<TcpListener>, Vec<Redirect>)> {
    let (mut listeners, mut redirects) = (Vec::new(), Vec::new());
    for address in addresses {
        let listener = runtime.block_on(async {
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                match TcpListener::bind(SocketAddr::new(address, 0)).await {
                    Err(_) if Instant::now() < end => tokio::time::sleep(Duration::from_millis(10)).await, // not there yet
                    result => return result,
                }
            }
        })?;
        redirects.push(Redirect::new(listener.local_addr()?, next(address)));
        listeners.push(listener);
    }
    Ok((listeners, redirects))
}

/// Where nobody is, on the adapter with this address. Doorman asks there whether somebody blocks the way to it.
pub(super) fn nobody(address: IpAddr) -> SocketAddr {
    SocketAddr::new(next(address), 9)
}

fn next(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(address) => IpAddr::V4((u32::from(address) + 1).into()),
        IpAddr::V6(address) => IpAddr::V6((u128::from(address) + 1).into()),
    }
}

/// An address of any adapter of this family.
pub(super) fn any(is_ipv4: bool) -> IpAddr {
    if is_ipv4 { [0u8; 4].into() } else { [0u16; 8].into() }
}
