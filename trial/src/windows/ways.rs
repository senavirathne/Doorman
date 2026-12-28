//! Follows the networks: which routes Doorman's adapter needs, and over which other adapter its own connections leave.

use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::ptr;
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    NotifyIpInterfaceChange, NotifyRouteChange2, NotifyUnicastIpAddressChange,
};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

use super::{check, names, network};
use crate::log;
use crate::name_servers::NameServers;
use crate::routes::{Prefix, Route, to_cover, way_outside, way_to};

/// One change often comes with others.
const PAUSE: Duration = Duration::from_millis(20);
/// Windows doesn't tell when an adapter gets other DNS servers. After a change, they come within seconds. So Doorman looks
/// again so often, with this many milliseconds in between.
const MORE_LOOKS: u32 = 20;
const TIME_BETWEEN: u32 = 250;

pub struct Ways {
    luid: u64,
    index: u32,
    /// Only what goes there passes Doorman, for a test next to other traffic. Everything does if this is empty.
    only: Vec<Prefix>,
    /// The programs of VPNs. Their own packets go around Doorman.
    vpns: Vec<String>,
    /// The servers of these VPNs. If a VPN doesn't make a route to its server, Doorman does.
    vpn_servers: Mutex<HashMap<IpAddr, Option<Route>>>,
    others: RwLock<Vec<Route>>,
    names: RwLock<NameServers>,
    /// The DNS servers that Windows has for Doorman's adapter.
    announced: Mutex<Vec<IpAddr>>,
}

impl Ways {
    pub fn new(luid: u64, only: Vec<Prefix>, vpns: Vec<String>) -> io::Result<Self> {
        let ways = Self {
            luid,
            index: network::index(luid)?,
            only,
            vpns,
            vpn_servers: Mutex::default(),
            others: RwLock::default(),
            names: RwLock::default(),
            announced: Mutex::default(),
        };
        *ways.others.write().unwrap() = ways.read()?.1;
        Ok(ways)
    }

    /// The routes of all adapters but Doorman's.
    pub fn others(&self) -> Vec<Route> {
        self.others.read().unwrap().clone()
    }

    /// The adapter that a connection would take without Doorman. None if there is no way.
    pub fn to(&self, address: IpAddr) -> Option<u32> {
        way_to(&self.others.read().unwrap(), address)
    }

    /// Whom to ask instead of this DNS server, if it belongs to a network that isn't used any more.
    pub fn instead_of(&self, server: SocketAddr) -> Option<SocketAddr> {
        self.names.read().unwrap().instead_of(server)
    }

    /// Whether this is the program of a VPN. Then its server gets a way of its own, and Doorman lets this packet go: the
    /// VPN sends it again. If Doorman passed it on, it would send it into the VPN once more.
    pub fn leaves_alone(&self, app: Option<&str>, server: IpAddr) -> bool {
        let is_vpn = app.is_some_and(|app| self.vpns.iter().any(|vpn| vpn.eq_ignore_ascii_case(app)));
        if is_vpn {
            self.vpn_servers.lock().unwrap().entry(server).or_insert_with(|| {
                log!("network\t{server} is the server of a VPN");
                None
            });
            if let Err(error) = self.update_routes() {
                log!("problem\tcan’t lead to the server of a VPN: {error}");
            }
        }
        is_vpn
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
        (*self.others.write().unwrap()).clone_from(&others);
        for (&server, made) in vpn_servers.iter_mut() {
            let prefix = Prefix::only(server);
            if !others.iter().any(|route| route.prefix == prefix) {
                *made = way_outside(&others, server);
                if let Some(way) = made {
                    network::add_route(prefix, way.interface, way.router)?;
                }
            }
        }
        let servers: Vec<IpAddr> = vpn_servers.keys().copied().collect();
        let wanted = if self.only.is_empty() { to_cover(&others, &servers) } else { self.only.clone() };
        for prefix in &wanted {
            if !own.iter().any(|route| route.prefix == *prefix) {
                network::add_route(*prefix, self.index, None)?;
            }
        }
        // Such as when a VPN ends, or a network has no IPv6 any more.
        for route in own.iter().filter(|route| !route.is_own_network && !wanted.contains(&route.prefix)) {
            network::remove_route(route.prefix, self.index, None)?;
        }
        Ok(())
    }

    /// The routes of Doorman's adapter, and those of the others.
    fn read(&self) -> io::Result<(Vec<Route>, Vec<Route>)> {
        Ok(network::routes()?.into_iter().partition(|route| route.interface == self.index))
    }

    fn update_names(&self) -> io::Result<()> {
        let somewhere = ["192.0.2.1", "2001:db8::1"].map(|address| address.parse().expect("this is an address"));
        let mut servers = Vec::new();
        for index in somewhere.into_iter().filter_map(|address| self.to(address)) {
            for server in names::servers(index)? {
                if !servers.contains(&server) {
                    servers.push(server);
                }
            }
        }
        self.names.write().unwrap().change(servers);
        Ok(())
    }

    /// Tells Windows which DNS servers Doorman's adapter has. This can take a while.
    pub fn announce_names(&self) -> io::Result<()> {
        let servers = self.names.read().unwrap().now().to_vec();
        let mut announced = self.announced.lock().unwrap();
        if *announced != servers {
            names::set_servers(self.luid, &servers)?;
            *announced = servers;
        }
        Ok(())
    }

    /// Adapts after each change, until the event `stop`.
    pub fn follow(&self, stop: HANDLE, mut on_change: impl FnMut(&[Route]) -> io::Result<()>) -> io::Result<()> {
        let changes = Changes::new()?;
        let (mut looks, mut state) = (MORE_LOOKS, None);
        loop {
            let start = Instant::now();
            let result = self.update().and_then(|()| on_change(&self.others()));
            let adapted = start.elapsed();
            if let Err(error) = result.and_then(|()| self.announce_names()) {
                // In the middle of a change, a route can be gone again before Doorman has used it.
                log!("problem\tcan’t follow the networks: {error}");
                looks = looks.max(1);
            }
            let now = (self.to(IpAddr::from([192, 0, 2, 1])), self.names.read().unwrap().now().to_vec());
            if state.as_ref() != Some(&now) {
                let (adapted, all) = (adapted.as_millis(), start.elapsed().as_millis());
                log!(
                    "network\tadapter {:?}, names from {:?}\tafter {adapted} ms, Windows after {all} ms",
                    now.0,
                    now.1
                );
                state = Some(now);
            }
            let time = if looks > 0 { TIME_BETWEEN } else { INFINITE };
            // SAFETY: both events are open.
            match unsafe { WaitForMultipleObjects(2, [stop, changes.event].as_ptr(), 0, time) } {
                WAIT_OBJECT_0 => return self.remove_ways(),
                WAIT_TIMEOUT => looks -= 1,
                _ => {
                    thread::sleep(PAUSE);
                    looks = MORE_LOOKS;
                }
            }
        }
    }

    /// Doorman's own adapter goes with all of its routes, but those to the servers of VPNs are on others.
    fn remove_ways(&self) -> io::Result<()> {
        for (server, made) in self.vpn_servers.lock().unwrap().drain() {
            if let Some(way) = made {
                network::remove_route(Prefix::only(server), way.interface, way.router)?;
            }
        }
        Ok(())
    }
}

/// Sets its event when a route, an adapter or an address changes.
struct Changes {
    event: HANDLE,
    notifications: [HANDLE; 3],
}

impl Changes {
    fn new() -> io::Result<Self> {
        // SAFETY: an event without a name. It stays open until the notifications have ended.
        unsafe {
            let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut changes = Self { event, notifications: [ptr::null_mut(); 3] };
            let [routes, adapters, addresses] = &mut changes.notifications;
            check(NotifyRouteChange2(AF_UNSPEC, Some(on_route), event, false, routes))?;
            check(NotifyIpInterfaceChange(AF_UNSPEC, Some(on_adapter), event, false, adapters))?;
            check(NotifyUnicastIpAddressChange(AF_UNSPEC, Some(on_address), event, false, addresses))?;
            Ok(changes)
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: after the first calls, nobody uses the event any more.
        unsafe {
            for notification in self.notifications {
                if !notification.is_null() {
                    CancelMibChangeNotify2(notification);
                }
            }
            CloseHandle(self.event);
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
