//! Leads what all apps send here, through an adapter that every new connection has to use.

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::{env, io, iter, thread};

use tokio::io::{AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tokio::task::spawn_blocking;

use super::apps::{Look, Program};
use super::calls::{Calls, Exchange};
use super::copies::ChangeWatch;
use super::essential::Essential;
use super::filter::{Decided, Filters, Watch, name_of};
use super::guard::{Blocking, Direct, Guard, Restrictions, UDP};
use super::interfaces;
use super::pings::Pings;
use super::state::{Access, Obstacle, State};
use super::stop::Stop;
use super::ways::{Ways, set_dead_ends};
use super::wintun::{self, Adapter};
use crate::log;
use crate::log::problem;
use crate::packet::{Ends, Packet, Protocol};
use crate::ping::Ping;
use crate::redirect::Redirect;
use crate::routes::{Prefix, Way, ways_out};

const ADAPTER: u128 = 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7e01;
/// In bytes, for packets that wait in the adapter.
const ROOM: u32 = 8 << 20;
/// So large a packet between an app and Doorman can be. On the internet, that is 1,500 bytes, but these never leave the PC. Fewer
/// and larger ones are less work, and Windows doesn't split what an app sends over UDP. With the largest ones that are possible,
/// uploads were slow at times.
const MTU: u32 = 9000;
/// So many threads at most wait for a server to answer. There are 512 for all that has to wait, and the rest goes on.
const MOST_WAITING_THREADS: usize = 256;
/// The adapter's own addresses. The next one after each is the guest's.
const ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(10, 255, 77, 1)), IpAddr::V6(Ipv6Addr::new(0xfd6f, 0x1c0a, 0x527e, 0x77, 0, 0, 0, 1))];
#[derive(Clone, Debug, Default)]
pub struct Settings {
    /// Only what goes there passes Doorman, for tests next to other traffic. Everything does if this is empty.
    pub only: Vec<Prefix>,
    /// The programs of VPNs that make no route to their server themselves, such as WireGuard.
    pub vpns: Vec<String>,
    /// Gets what apps send over QUIC, and refuses it. So they use TCP instead, where Doorman sees the site.
    pub quic_refuser: Option<SocketAddr>,
    /// Where Doorman keeps what it has to remember. Only administrators may change anything there.
    pub folder: PathBuf,
}

/// Doorman's own network on this PC. Apps come to it when `run` leads them here.
pub struct Network {
    settings: Settings,
    runtime: Handle,
    adapter: Arc<Adapter>,
    ways: Arc<Ways>,
    calls: Calls,
    wishes: Mutex<Wishes>,
    blocking: Arc<Blocking>,
    on_blocked: OnceLock<Box<OnBlocked>>,
    /// A thread notices at once when a server answers. With tokio, that can take a tick of Windows' clock longer. But an app can
    /// try hundreds of servers that never answer, so only some of them get a thread.
    waiting: Arc<Semaphore>,
    start: Instant,
}

type OnBlocked = dyn Fn(Blocked) + Send + Sync;

/// Something that Windows' filter has blocked, because it didn't pass Doorman.
#[derive(Clone, Debug)]
pub struct Blocked {
    /// The path of the program, in small letters.
    pub app: String,
    pub ends: Ends,
    pub is_udp: bool,
}

/// What Doorman wants right now.
#[derive(Clone, Default, PartialEq)]
struct Wishes {
    is_off: bool,
    restrictions: Restrictions,
}

/// A TCP connection that an app has opened.
pub struct Opening {
    pub ends: Ends,
    /// None if Windows doesn't say who it is.
    pub app: Option<Program>,
    /// When its first packet came.
    pub start: Instant,
    /// How long it took to find the program.
    pub search: Duration,
}

/// Lets everything connect again that a crash in strict mode has shut out. This is for when Doorman doesn't run.
pub fn open_again() -> io::Result<()> {
    Filters::remove_lasting().and_then(|()| set_dead_ends(&[]))
}

/// Whether that is so now. This is also for when Doorman doesn't run.
pub fn is_shut_out() -> bool {
    interfaces::dead_ends().is_ok_and(|ends| !ends.is_empty())
}

impl Network {
    /// Makes the adapter. It leads nobody here yet.
    pub fn new(settings: Settings, runtime: Handle) -> io::Result<Self> {
        let start = Instant::now();
        Filters::take_place()?;
        let adapter = Arc::new(Adapter::create(&library()?, "Doorman", ADAPTER, ROOM)?);
        set_up(&adapter, ADDRESSES, MTU)?;
        let ways = Ways::new(adapter.luid(), settings.only.clone(), settings.vpns.clone(), &settings.folder)?;
        let ways = Arc::new(ways);
        let calls = Calls::new(adapter.clone(), ways.clone(), runtime.clone(), settings.quic_refuser);
        let (wishes, blocking, on_blocked) = Default::default();
        let waiting = Arc::new(Semaphore::new(MOST_WAITING_THREADS));
        Ok(Self { settings, runtime, adapter, ways, calls, wishes, blocking, on_blocked, waiting, start })
    }

    /// Whether Doorman wants to decide about new connections. The open ones stay here, either way.
    pub fn turn(&self, is_on: bool) {
        self.wish(|wishes| wishes.is_off = !is_on);
    }

    /// The paths of the programs that may not use the network at all, also while somebody shuts Doorman out.
    pub fn block(&self, apps: BTreeSet<String>) {
        self.wish(|wishes| wishes.restrictions.blocked_apps = apps);
    }

    /// Whether nothing may connect while Doorman can't take the connections, such as while another program shuts it out. This is
    /// also for the time after a crash, until Doorman runs again. Else apps connect without it then.
    pub fn be_strict(&self, is_strict: bool) {
        self.wish(|wishes| wishes.restrictions.is_strict = is_strict);
    }

    /// What Doorman can do now. The first value only counts once `run` is ready.
    pub fn state(&self) -> watch::Receiver<State> {
        self.ways.state()
    }

    /// What the apps exchange over UDP through Doorman right now, such as in calls. QUIC isn't there if somebody refuses it.
    pub fn exchanges(&self) -> Vec<Exchange> {
        self.calls.list()
    }

    /// Asks this before an app exchanges something with somebody new over UDP. The answer counts until `ask_again`, or until
    /// nobody has said anything for a minute.
    pub fn on_call(&self, may_begin: impl Fn(Option<&Program>, Ends) -> bool + Send + Sync + 'static) {
        self.calls.on_call(Box::new(may_begin));
    }

    /// For everybody whom this has turned away.
    pub fn ask_again(&self) {
        self.calls.ask_again();
    }

    /// From now on, apps can send and get nothing through Doorman at these ports of UDP. This is for calls that have begun.
    pub fn stop_ports(&self, ports: BTreeSet<u16>) {
        self.wish(|wishes| wishes.restrictions.stopped_ports = ports);
    }

    /// The connections that go past Doorman, because they are older than it. They stay until they end by themselves.
    pub fn older_connections(&self) -> Vec<(Program, Ends)> {
        let mut wishes = self.wishes.lock().unwrap();
        let older = &mut wishes.restrictions.older;
        if older.is_empty() {
            return Vec::new();
        }
        let look = Look::default();
        let mut open = look.connections();
        open.retain(|(_, ends)| older.contains(ends));
        let count = older.len();
        older.retain(|ends| open.iter().any(|(_, open)| open == ends));
        if older.len() < count {
            self.ways.doubt(); // nobody else should use the gap
        }
        open.into_iter().filter_map(|(process, ends)| Some((look.program(process)?, ends))).collect()
    }

    /// Ends some of them. The app hears it with the next thing that it sends.
    pub fn end_older(&self, ended: &[Ends]) {
        self.wish(|wishes| wishes.restrictions.older.retain(|ends| !ended.contains(ends)));
    }

    /// What has to happen to everything that goes directly, which Windows' filter does then. That is what goes to devices
    /// nearby, and all the rest too while Doorman has to step aside. For calls and the like, they always count everywhere. The
    /// first one that fits decides.
    pub fn restrict_direct(&self, rules: Vec<Direct>) {
        self.wish(|wishes| wishes.restrictions.direct = rules);
    }

    /// Hands over what Windows' filter blocks because of that. Something that an app tries all the time comes once a minute.
    pub fn on_blocked(&self, tell: impl Fn(Blocked) + Send + Sync + 'static) {
        let _ = self.on_blocked.set(Box::new(tell)); // once is enough
    }

    fn wish(&self, change: impl FnOnce(&mut Wishes)) {
        let mut wishes = self.wishes.lock().unwrap();
        let before = wishes.clone();
        change(&mut wishes);
        if *wishes != before {
            self.ways.doubt();
        }
    }

    /// Leads everything here until somebody sets `stop`. Each TCP connection of an app goes to `pass`, which passes it on, or
    /// not. Once that has ended, so has the connection.
    pub fn run<Passing>(
        self: &Arc<Self>,
        stop: &Stop,
        on_ready: impl FnOnce(),
        pass: impl Fn(TcpStream, Opening) -> Passing + Clone + Send + 'static,
    ) -> io::Result<()>
    where
        Passing: Future<Output = ()> + Send + 'static,
    {
        let (ways, runtime) = (&self.ways, &self.runtime);
        let mut guard = Guard::new(&self.settings, self.adapter.luid(), ADDRESSES[0], self.blocking.clone());
        let (listeners, redirects) = listen(runtime, ADDRESSES)?;
        let (newcomers, welcomed) = channel();
        let relay = Arc::new(Relay::new(self.clone(), redirects, newcomers));
        let adapt = |guard: &mut Guard| {
            let Wishes { is_off, mut restrictions } = self.wishes.lock().unwrap().clone();
            ways.end_dead(restrictions.is_strict)?;
            if is_off {
                guard.rest(ways.exits()?)?;
                return ways.set_access(Access::Off, relay.are_open());
            }
            let lead_back = ways.lead_back();
            let access = guard.ask(ways.exits()?, lead_back, restrictions.is_strict)?;
            if access == Access::Aside {
                // Apps connect without Doorman then. That has to work before their way leads there.
                guard.restrict(access, restrictions, &ways.others(), ways.name_servers())?;
                ways.set_access(access, relay.are_open())?;
            } else {
                // The other way round: once new connections come to Doorman, the ones around it can stop.
                ways.set_access(access, relay.are_open())?;
                if guard.is_aside() && self.settings.only.is_empty() {
                    restrictions = self.spare_open();
                }
                guard.restrict(access, restrictions, &ways.others(), ways.name_servers())?;
            }
            if lead_back {
                ways.note_obstacle(Obstacle::Forwarding);
            }
            Ok(())
        };

        let (telling, told) = (self.clone(), Mutex::default());
        let watch = Watch::new(false, move |decided| {
            let Some(filter) = decided.filter else { return };
            if decided.ends.destination == nobody(ADDRESSES[0]) {
                if let Ok(by) = name_of(filter) {
                    telling.ways.note_obstacle(Obstacle::Filter(by));
                }
            } else if telling.blocking.has(filter) && !telling.calls.have(decided.ends) {
                telling.tell_about(&decided, &told); // but not about calls that `exchanges` has
            }
        })?;
        let doubting = ways.clone();
        let changes = ChangeWatch::new(move || doubting.doubt())?;
        for listener in listeners {
            runtime.spawn(relay.clone().accept(listener, pass.clone()));
        }
        let welcoming = relay.clone();
        thread::spawn(move || welcoming.welcome(welcomed)); // it ends with this program

        // Leads apps here until somebody stops it.
        let lead = || {
            let _essential = Essential;
            adapt(&mut guard)?;
            if self.settings.only.is_empty() {
                ways.announce_names()?;
            }
            log!("ready\t{} ms\tWintun {}", self.start.elapsed().as_millis(), self.adapter.driver_version());
            on_ready();
            ways.follow(stop.handle(), || {
                adapt(&mut guard)?;
                self.calls.move_over();
                Ok(())
            })?;
            // From here on, apps connect without Doorman. All the rest can take a while.
            guard.open()?;
            ways.set_access(Access::Aside, [false; 2])
        };
        thread::scope(|scope| {
            let packets = scope.spawn(|| {
                let result = relay.pass_packets();
                stop.set(); // if the adapter has gone, nobody gets here any more
                result
            });
            let result = lead();
            stop.set();
            self.adapter.stop();
            packets.join().expect("no part of this panics").and(result)
        })?;
        drop((watch, changes));
        self.calls.report_open();
        log!(
            "stopped\t{} packets lost for want of room, {} of calls that Windows didn't take",
            self.adapter.refused(),
            self.calls.refused()
        );
        Ok(())
    }

    /// Notes the connections that go past Doorman now, so that they may do so until they end. While Doorman was off, those that
    /// it already had have stayed here.
    fn spare_open(&self) -> Restrictions {
        let open = Look::default().connections().into_iter().map(|(_, ends)| ends);
        let past = open.filter(|ends| !ADDRESSES.contains(&ends.source.ip())).collect();
        let mut wishes = self.wishes.lock().unwrap();
        wishes.restrictions.older = past;
        wishes.restrictions.clone()
    }

    fn tell_about(&self, decided: &Decided, told: &Mutex<HashMap<(String, Ends), Instant>>) {
        const PAUSE: Duration = Duration::from_secs(60);
        {
            let mut told = told.lock().unwrap();
            told.retain(|_, last| last.elapsed() < PAUSE);
            if told.insert((decided.app.clone(), decided.ends), Instant::now()).is_some() {
                return;
            }
        }
        if let (Some(tell), Some(app)) = (self.on_blocked.get(), decided.path()) {
            tell(Blocked { app, ends: decided.ends, is_udp: decided.protocol == UDP });
        }
    }

    /// Connects to a server as if Doorman weren't there, and sends what the app has already said.
    pub async fn connect(&self, server: SocketAddr, first: Vec<u8>) -> io::Result<TcpStream> {
        let server = self.ways.instead_of(server).unwrap_or(server);
        let way = self.way_to(server).ok_or(io::ErrorKind::NetworkUnreachable)?;
        let connection = if let Ok(turn) = self.waiting.clone().try_acquire_owned() {
            let connecting = spawn_blocking(move || {
                let _turn = turn; // until the thread is free again, also if the app has given up before
                interfaces::connect(server, way, &first)
            });
            let connection = connecting.await.expect("no part of this panics")?;
            connection.set_nonblocking(true)?;
            TcpStream::from_std(connection)?
        } else {
            let socket = if server.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }?;
            interfaces::use_interface(&socket, server.is_ipv4(), way)?;
            let mut connection = socket.connect(server).await?;
            connection.set_nodelay(true)?;
            connection.write_all(&first).await?;
            connection
        };
        if ADDRESSES.contains(&connection.local_addr()?.ip()) {
            self.ways.note_return(); // Windows has led it through Doorman's own adapter
            return Err(io::ErrorKind::NetworkUnreachable.into());
        }
        Ok(connection)
    }

    /// The routers that lead to the internet over IPv4, each with the number of its adapter. The one in use comes first.
    pub fn ways_out(&self) -> Vec<Way> {
        ways_out(&self.ways.others())
    }

    /// The number of the adapter that leads to a server without Doorman. None if there is no way.
    pub fn way_to(&self, server: SocketAddr) -> Option<u32> {
        self.ways.to(server)
    }
}

/// What the adapter gets goes to Doorman, and the answers back to the apps.
struct Relay {
    network: Arc<Network>,
    pings: Pings,
    /// For IPv4 and IPv6.
    redirects: Vec<Redirect>,
    /// So many TCP connections are open, for IPv4 and IPv6.
    open: [AtomicUsize; 2],
    /// New connections that the listener hasn't got yet.
    begun: Mutex<HashMap<Ends, Opening>>,
    /// First packets on their way to `welcome`, and when they came.
    newcomers: Sender<(Instant, Vec<u8>)>,
}

impl Relay {
    fn new(network: Arc<Network>, redirects: Vec<Redirect>, newcomers: Sender<(Instant, Vec<u8>)>) -> Self {
        let (adapter, ways, runtime) = (network.adapter.clone(), network.ways.clone(), network.runtime.clone());
        Self {
            pings: Pings { adapter, ways, runtime },
            redirects,
            open: Default::default(),
            begun: Mutex::default(),
            newcomers,
            network,
        }
    }

    /// Whether anything goes through here, for IPv4 and IPv6.
    fn are_open(&self) -> [bool; 2] {
        let calls = self.network.calls.go_on();
        [0, 1].map(|family| calls[family] || self.open[family].load(Ordering::Relaxed) > 0)
    }

    /// Handles the packets of the adapter until it stops.
    fn pass_packets(&self) -> io::Result<()> {
        let _essential = Essential;
        while let Some(mut bytes) = self.network.adapter.receive()? {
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
            if self.redirect(ends.source).is_for_nobody(ends) {
                continue; // Doorman only wants to know whether it can send this
            }
            let is_new = match packet.protocol() {
                Protocol::Tcp => packet.is_first(),
                Protocol::Udp => !self.network.calls.send(ends, packet.payload()),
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
        let _essential = Essential;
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
                            let app = look.opener(ends);
                            if self.network.ways.leaves_alone(app.as_ref(), ends.destination) {
                                continue;
                            }
                            if app.as_ref().is_some_and(Program::is_doorman) && !ADDRESSES.contains(&ends.source.ip()) {
                                self.network.ways.note_return(); // this should have left over another card
                                continue; // Windows sends it again after a second, and then it can leave
                            }
                            let opening = Opening { ends, app, start, search: start.elapsed() };
                            self.begun.lock().unwrap().insert(ends, opening);
                        }
                        self.redirect_packet(&mut packet);
                    }
                    Protocol::Udp => self.network.calls.pass_on(ends, packet.payload(), &look),
                }
            }
        }
    }

    fn redirect_packet(&self, packet: &mut Packet) {
        let ends = packet.ends();
        if let Some(ends) = self.redirect(ends.source).new_ends(ends, packet.is_first(), Instant::now()) {
            packet.readdress(ends);
            self.network.adapter.send(packet.bytes().len(), |room| room.copy_from_slice(packet.bytes()));
        }
    }

    fn redirect(&self, end: SocketAddr) -> &Redirect {
        &self.redirects[family(end)]
    }

    async fn accept<Passing>(
        self: Arc<Self>,
        listener: TcpListener,
        pass: impl Fn(TcpStream, Opening) -> Passing + Clone + Send + 'static,
    ) where
        Passing: Future<Output = ()> + Send + 'static,
    {
        let _essential = Essential;
        loop {
            match listener.accept().await {
                Ok((app, other_end)) => {
                    let opening = self.redirect(other_end).original(other_end);
                    let opening = opening.and_then(|ends| self.begun.lock().unwrap().remove(&ends));
                    let Some(opening) = opening else { continue };
                    let is_own = opening.app.as_ref().is_some_and(Program::is_doorman);
                    if is_own && self.network.ways.has_come_back() {
                        continue; // it would only come back once more
                    }
                    let (relay, pass) = (self.clone(), pass.clone());
                    tokio::spawn(async move {
                        relay.open[family(other_end)].fetch_add(1, Ordering::Relaxed);
                        if is_own {
                            let _ = relay.pass_own(app, opening.ends.destination).await; // the other part of Doorman hears of it
                        } else {
                            pass(app, opening).await;
                        }
                        relay.redirect(other_end).end(other_end);
                        relay.open[family(other_end)].fetch_sub(1, Ordering::Relaxed);
                    });
                }
                Err(error) => problem("can’t accept a connection", error),
            }
        }
    }

    /// Doorman has connections of its own, such as for blocklists. Windows leads them here like all others.
    async fn pass_own(&self, mut own: TcpStream, server: SocketAddr) -> io::Result<()> {
        let mut server = self.network.connect(server, Vec::new()).await?;
        own.set_nodelay(true)?;
        copy_bidirectional(&mut own, &mut server).await.map(drop)
    }
}

/// The place of an address in a pair for IPv4 and IPv6.
fn family(end: SocketAddr) -> usize {
    usize::from(end.is_ipv6())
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
