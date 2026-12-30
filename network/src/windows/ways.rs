//! Follows the networks: which routes Doorman's adapter needs, and over which other adapter its own connections leave.

use std::collections::HashMap;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use std::{fs, io, mem};

use tokio::sync::watch;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    NotifyIpInterfaceChange, NotifyRouteChange2, NotifyUnicastIpAddressChange,
};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

use super::apps::Program;
use super::state::{Access, Obstacle, State};
use super::{check, interfaces, names, profiles};
use crate::log;
use crate::log::problem;
use crate::name_servers::NameServers;
use crate::others::Exit;
use crate::routes::{Prefix, Route, Way, exits, last_resort, lead_back, to_cover, way_only_to, way_outside, way_to};

/// One change often comes with others.
const PAUSE: Duration = Duration::from_millis(20);
/// Windows doesn't tell when an adapter gets other DNS servers. After a change, they come within seconds. So Doorman looks
/// again so often, with this many milliseconds in between.
const MORE_LOOKS: u32 = 20;
const TIME_BETWEEN: u32 = 250;
/// While somebody has switched Doorman off, it looks so often whether the last connections have ended. And while it has to step
/// aside, whether it can come back. Windows doesn't tell about each reason that ends.
const TIME_WHILE_OFF: u32 = 5_000;
/// What Windows returns if the second event has been set.
const CHANGE: u32 = WAIT_OBJECT_0 + 1;
/// Where Windows' own VPN (IKEv2) agrees on the keys with its server.
const KEYS: [u16; 2] = [500, 4500];
pub const WINDOWS_SERVICES: &str = r"C:\Windows\System32\svchost.exe";
/// More than any other route has. The metric of the adapter comes on top of it.
const LAST: u32 = 9_999;
/// Nobody has these addresses. The way to them is the one to the internet.
const SOMEWHERE: [SocketAddr; 2] = [
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 443),
    SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)), 443),
];

pub struct Ways {
    luid: u64,
    index: u32,
    /// Only what goes there passes Doorman, for a test next to other traffic. Everything does if this is empty.
    only: Vec<Prefix>,
    /// The programs of VPNs. Their own packets go around Doorman.
    vpns: Vec<String>,
    /// The servers of these VPNs, and the ways that Doorman has made to them. A VPN can also do that itself.
    vpn_servers: Mutex<HashMap<IpAddr, Option<Way>>>,
    /// Has the servers of VPNs, one on each line. When Doorman doesn't know a server yet, the first packet to it gets lost,
    /// and a VPN can wait for seconds until it sends the next one. So this only happens once.
    file: PathBuf,
    others: RwLock<Vec<Route>>,
    names: RwLock<NameServers>,
    /// The DNS servers that Windows has for Doorman's adapter.
    announced: Mutex<Vec<IpAddr>>,
    /// And whether open connections stay with Doorman although new ones go around it, for IPv4 and IPv6.
    access: Mutex<(Access, [bool; 2])>,
    /// Whether nothing may take another way when Doorman is suddenly gone. Windows' filter takes care of the programs, but it
    /// doesn't see what Linux and virtual machines send. So all ways to Doorman are dead ends then.
    has_dead_ends: AtomicBool,
    state: watch::Sender<State>,
    /// Whether one of Doorman's own connections has come back to it since the last change of the networks.
    has_come_back: AtomicBool,
    changes: Changes,
    /// Somebody has changed a filter.
    doubt: Event,
}

impl Ways {
    pub fn new(luid: u64, only: Vec<Prefix>, vpns: Vec<String>, folder: &Path) -> io::Result<Self> {
        let file = folder.join("vpn-servers.txt");
        let ways = Self {
            luid,
            index: interfaces::index(luid)?,
            only,
            vpns,
            vpn_servers: Mutex::new(read_servers(&file)?.into_iter().map(|server| (server, None)).collect()),
            file,
            others: RwLock::default(),
            names: RwLock::default(),
            announced: Mutex::default(),
            access: Mutex::new((Access::Aside, [false; 2])), // until somebody says that Doorman is ready
            has_dead_ends: AtomicBool::new(false),
            state: watch::Sender::new(State { access: Access::Aside, obstacle: None }),
            has_come_back: AtomicBool::new(false),
            changes: Changes::new()?,
            doubt: Event::new()?,
        };
        *ways.others.write().unwrap() = ways.read()?.1;
        ways.update_names()?;
        Ok(ways)
    }

    /// The routes of all adapters but Doorman's.
    pub fn others(&self) -> Vec<Route> {
        self.others.read().unwrap().clone()
    }

    /// The adapter that a connection would take without Doorman. None if there is no way.
    pub fn to(&self, server: SocketAddr) -> Option<u32> {
        match server {
            SocketAddr::V6(server) if server.scope_id() != 0 => Some(server.scope_id()),
            _ => way_to(&self.others.read().unwrap(), server.ip()),
        }
    }

    /// The DNS servers of all adapters.
    pub fn name_servers(&self) -> Vec<IpAddr> {
        self.names.read().unwrap().present().to_vec()
    }

    /// Whom to ask instead of this DNS server, such as when its network isn't used any more.
    pub fn instead_of(&self, server: SocketAddr) -> Option<SocketAddr> {
        self.names.read().unwrap().instead_of(server)
    }

    /// Whether this is the program of a VPN. Then its server gets a way of its own, and Doorman lets this packet go: the
    /// VPN sends it again. If Doorman passed it on, it would send it into the VPN once more.
    pub fn leaves_alone(&self, app: Option<&Program>, server: SocketAddr) -> bool {
        let is = |path: &str| app.is_some_and(|app| app.path.eq_ignore_ascii_case(path));
        let is_vpn = self.vpns.iter().any(|vpn| is(vpn)) || KEYS.contains(&server.port()) && is(WINDOWS_SERVICES);
        let server = server.ip();
        if is_vpn {
            self.vpn_servers.lock().unwrap().entry(server).or_insert_with(|| {
                log!("network\t{server} is the server of a VPN");
                None
            });
            if let Err(error) = self.update_routes() {
                problem("can’t lead to the server of a VPN", error);
            }
        }
        is_vpn
    }

    /// New connections go to Doorman, or around it. In that case, those stay with it that are open already, for IPv4 and IPv6.
    pub fn set_access(&self, access: Access, open: [bool; 2]) -> io::Result<()> {
        let stay = if matches!(access, Access::Aside | Access::Off) { open } else { [false; 2] };
        let before = mem::replace(&mut *self.access.lock().unwrap(), (access, stay));
        if before.0 != access {
            self.state.send_replace(State { access, obstacle: None });
        }
        if before != (access, stay) {
            let rest = if stay == [false; 2] { "" } else { ", but not for open connections" };
            log!("network\taccess to Doorman: {access:?}{rest}");
            self.update_routes()?;
        }
        Ok(())
    }

    /// Whether the ways to Doorman are dead ends when it is suddenly gone.
    pub fn end_dead(&self, are_dead: bool) -> io::Result<()> {
        if self.has_dead_ends.swap(are_dead, Ordering::Relaxed) == are_dead { Ok(()) } else { self.update_routes() }
    }

    /// What Doorman can do now, and what keeps it from more. It changes at once.
    pub fn state(&self) -> watch::Receiver<State> {
        self.state.subscribe()
    }

    /// Only the first one that it finds counts, until the access changes.
    pub fn note_obstacle(&self, obstacle: Obstacle) {
        let rest = match self.access() {
            Access::Aside => "Doorman only blocks apps, and can't filter sites",
            Access::Closed => "nothing gets out",
            Access::Open | Access::Off => return,
        };
        let (reason, details) = match &obstacle {
            Obstacle::Filter(name) => {
                ("another program shuts Doorman out. Until that ends or Windows starts again", name.clone())
            }
            Obstacle::Forwarding => (
                "Windows ignores which network card Doorman uses, as in a mobile hotspot. Until that ends",
                String::new(),
            ),
        };
        let is_new = self.state.send_if_modified(|state| {
            let is_new = state.obstacle.is_none();
            state.obstacle.get_or_insert(obstacle);
            is_new
        });
        if is_new {
            problem(&format!("{reason}, {rest}"), &details);
        }
    }

    fn access(&self) -> Access {
        self.access.lock().unwrap().0
    }

    /// Lets `follow` look once, because somebody has changed a filter, or wants something else from Doorman.
    pub fn doubt(&self) {
        self.doubt.set();
    }

    /// Adapts to the routes and the DNS servers of the others.
    pub fn update(&self) -> io::Result<()> {
        self.update_routes()?;
        if self.only.is_empty() {
            self.update_names()?;
        }
        Ok(())
    }

    fn update_routes(&self) -> io::Result<()> {
        let mut vpn_servers = self.vpn_servers.lock().unwrap();
        let (own, others) = self.read()?;
        if mem::replace(&mut *self.others.write().unwrap(), others.clone()) != others {
            self.has_come_back.store(false, Ordering::Relaxed); // now it could be different
        }
        for (&server, made) in vpn_servers.iter_mut() {
            let (now, wanted) = (way_only_to(&others, server), way_outside(&others, server));
            let is_from_vpn = now.is_some() && now != *made;
            if now != wanted && !is_from_vpn {
                if let Some(old) = now {
                    remove_way(server, old)?;
                }
                if let Some(new) = wanted {
                    interfaces::add_route(Prefix::only(server), new.interface, Some(new.router), 0)?;
                }
                *made = wanted;
            }
        }
        let (access, stay) = *self.access.lock().unwrap();
        let (wanted, metric) = match access {
            Access::Aside | Access::Off => (last_resort(stay), LAST),
            Access::Open | Access::Closed => (self.covered(&others), 0),
        };
        for prefix in &wanted {
            if !own.iter().any(|route| route.prefix == *prefix) {
                interfaces::add_route(*prefix, self.index, None, metric)?;
            }
        }
        // Such as when a VPN ends, or a network has no IPv6 any more.
        for route in own.iter().filter(|route| !route.is_own_network && !wanted.contains(&route.prefix)) {
            interfaces::remove_route(route.prefix, self.index, None)?;
        }
        let is_wanted = self.has_dead_ends.load(Ordering::Relaxed) && matches!(access, Access::Open | Access::Closed);
        set_dead_ends(if is_wanted { &wanted } else { &[] })
    }

    /// The adapters over which connections would leave without Doorman, for IPv4 and IPv6. The filters of others are about
    /// them. If nobody can say what kind of network one leads to, it counts as each of them.
    pub fn exits(&self) -> io::Result<[Vec<Exit>; 2]> {
        let others = self.others.read().unwrap();
        let [ipv4, ipv6] = exits(&others, &self.covered(&others));
        let profiles = profiles::read().inspect_err(|error| problem("can’t tell the kinds of networks", error));
        let details = |adapters: Vec<u32>| -> io::Result<Vec<Exit>> {
            let mut exits = Vec::new();
            for (adapter, number) in adapters.into_iter().map(interfaces::adapter).collect::<io::Result<Vec<_>>>()? {
                let one = profiles.as_ref().map(|known| [known.get(&number).copied().unwrap_or(profiles::PUBLIC)]);
                let possible: &[u32] = one.as_ref().map_or(&profiles::ALL, |one| one);
                exits.extend(possible.iter().map(|&profile| Exit { profile, ..adapter }));
            }
            Ok(exits)
        };
        Ok([details(ipv4)?, details(ipv6)?])
    }

    /// Whether Doorman's own connections would come back to it.
    pub fn lead_back(&self) -> bool {
        let others = self.others.read().unwrap();
        self.has_come_back() || lead_back(&others, &self.covered(&others))
    }

    /// One of them has come back, although nothing said that it would. Until the networks change, Doorman steps aside.
    pub fn note_return(&self) {
        if !self.has_come_back.swap(true, Ordering::Relaxed) {
            self.doubt();
        }
    }

    pub fn has_come_back(&self) -> bool {
        self.has_come_back.load(Ordering::Relaxed)
    }

    /// What goes to Doorman when it is ready.
    fn covered(&self, others: &[Route]) -> Vec<Prefix> {
        if self.only.is_empty() { to_cover(others) } else { self.only.clone() }
    }

    /// The routes of Doorman's adapter, and those of the others.
    fn read(&self) -> io::Result<(Vec<Route>, Vec<Route>)> {
        Ok(interfaces::routes()?.into_iter().partition(|route| route.interface == self.index))
    }

    fn update_names(&self) -> io::Result<()> {
        let mut all = names::servers()?;
        all.remove(&self.index);
        let adapters = interfaces::adapters()?;
        let metric = |index: u32| [true, false].iter().filter_map(|it| Some(adapters.get(&(index, *it))?.metric)).min();
        // Windows prefers the servers of the adapter that it likes best. For a company's VPN, that isn't the one to the
        // internet, but only its servers know the company's names.
        let is_way = |index: u32| SOMEWHERE.iter().any(|it| self.to(*it) == Some(index));
        let with_servers = all.iter().filter(|(_, servers)| !servers.is_empty());
        let best = with_servers.filter_map(|(&index, servers)| Some((metric(index)?, !is_way(index), index, servers)));
        let now = best.min().map(|(.., servers)| servers.clone()).unwrap_or_default();
        let all: Vec<SocketAddr> = all.into_values().flatten().collect();
        self.names.write().unwrap().change(now, &all);
        Ok(())
    }

    /// Tells Windows which DNS servers Doorman's adapter has. This can take a while.
    pub fn announce_names(&self) -> io::Result<()> {
        let servers: Vec<IpAddr> = match self.access() {
            Access::Open | Access::Closed => self.names.read().unwrap().now().iter().map(SocketAddr::ip).collect(),
            Access::Aside | Access::Off => Vec::new(),
        };
        let mut announced = self.announced.lock().unwrap();
        if *announced != servers {
            names::set_servers(self.luid, &servers)?;
            *announced = servers;
        }
        Ok(())
    }

    /// Adapts after each change, until the event `stop`.
    pub fn follow(&self, stop: HANDLE, mut on_change: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let (mut looks, mut state) = (MORE_LOOKS, None);
        loop {
            let start = Instant::now();
            let result = self.update().and_then(|()| on_change());
            let adapted = start.elapsed();
            if let Err(error) = result.and_then(|()| self.announce_names()) {
                // In the middle of a change, a route can be gone again before Doorman has used it.
                problem("can’t follow the networks", error);
                looks = looks.max(1);
            }
            let now = (self.to(SOMEWHERE[0]), self.names.read().unwrap().now().to_vec());
            if state.as_ref() != Some(&now) {
                let (adapted, all) = (adapted.as_millis(), start.elapsed().as_millis());
                log!(
                    "network\tadapter {:?}, names from {:?}\tafter {adapted} ms, Windows after {all} ms",
                    now.0,
                    now.1
                );
                state = Some(now);
            }
            let (access, stay) = *self.access.lock().unwrap();
            let time = match access {
                _ if looks > 0 => TIME_BETWEEN,
                Access::Open => INFINITE,
                Access::Off if stay == [false; 2] => INFINITE,
                Access::Off | Access::Aside | Access::Closed => TIME_WHILE_OFF,
            };
            let events = [stop, self.changes.event.0, self.doubt.0];
            // SAFETY: all of them are open.
            match unsafe { WaitForMultipleObjects(3, events.as_ptr(), 0, time) } {
                WAIT_OBJECT_0 => {
                    if let Err(error) = self.remove_ways() {
                        problem("can’t leave the ways as they were", error);
                    }
                    return Ok(());
                }
                CHANGE => {
                    thread::sleep(PAUSE);
                    looks = MORE_LOOKS;
                }
                _ => looks = looks.saturating_sub(1),
            }
        }
    }

    /// Doorman's own adapter goes with all of its routes, but those to the servers of VPNs are on others.
    fn remove_ways(&self) -> io::Result<()> {
        let mut vpn_servers = self.vpn_servers.lock().unwrap();
        let servers = vpn_servers.keys().map(|server| format!("{server}\n")).collect::<String>();
        let result = fs::write(&self.file, servers);
        for (server, way) in vpn_servers.drain().filter_map(|(server, made)| Some((server, made?))) {
            remove_way(server, way)?;
        }
        set_dead_ends(&[])?;
        result
    }
}

/// These, and no others, also of those from before a crash.
pub fn set_dead_ends(wanted: &[Prefix]) -> io::Result<()> {
    let there = interfaces::dead_ends()?;
    wanted.iter().filter(|prefix| !there.contains(prefix)).try_for_each(|prefix| interfaces::add_dead_end(*prefix))?;
    there.iter().filter(|prefix| !wanted.contains(prefix)).try_for_each(|prefix| interfaces::remove_dead_end(*prefix))
}

fn remove_way(server: IpAddr, way: Way) -> io::Result<()> {
    interfaces::remove_route(Prefix::only(server), way.interface, Some(way.router))
}

fn read_servers(file: &Path) -> io::Result<Vec<IpAddr>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text.lines().filter_map(|line| line.parse().ok()).collect()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// It is set until somebody has waited for it.
struct Event(HANDLE);

// SAFETY: Windows allows its use from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: an event without a name.
        let event = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(event)) }
    }

    fn set(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the event is open, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Sets its event when a route, an adapter or an address changes.
struct Changes {
    /// Rust drops this after the notifications have ended.
    event: Event,
    notifications: [HANDLE; 3],
}

// SAFETY: Windows allows their use from any thread.
unsafe impl Send for Changes {}
unsafe impl Sync for Changes {}

impl Changes {
    fn new() -> io::Result<Self> {
        let mut changes = Self { event: Event::new()?, notifications: [ptr::null_mut(); 3] };
        let (event, [routes, adapters, addresses]) = (changes.event.0, &mut changes.notifications);
        // SAFETY: the event stays open until the notifications have ended.
        unsafe {
            check(NotifyRouteChange2(AF_UNSPEC, Some(on_route), event, false, routes))?;
            check(NotifyIpInterfaceChange(AF_UNSPEC, Some(on_adapter), event, false, adapters))?;
            check(NotifyUnicastIpAddressChange(AF_UNSPEC, Some(on_address), event, false, addresses))?;
        }
        Ok(changes)
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        for notification in self.notifications.into_iter().filter(|it| !it.is_null()) {
            // SAFETY: each has begun, and ends once.
            unsafe { CancelMibChangeNotify2(notification) };
        }
    }
}

unsafe extern "system" fn on_route(event: *const c_void, _: *const MIB_IPFORWARD_ROW2, _: MIB_NOTIFICATION_TYPE) {
    // SAFETY: it is the event of `Changes`, which is open.
    unsafe { SetEvent(event.cast_mut()) };
}

unsafe extern "system" fn on_adapter(event: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
    // SAFETY: it is the event of `Changes`, which is open.
    unsafe { SetEvent(event.cast_mut()) };
}

unsafe extern "system" fn on_address(
    event: *const c_void,
    _: *const MIB_UNICASTIPADDRESS_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: it is the event of `Changes`, which is open.
    unsafe { SetEvent(event.cast_mut()) };
}
