//! Follows the networks: which routes Doorman's adapter needs, and over which other adapter its own connections leave.

use std::ffi::c_void;
use std::io;
use std::net::IpAddr;
use std::ptr;
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
    NotifyRouteChange2,
};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

use super::guard::Guard;
use super::{check, names, network};
use crate::log;
use crate::routes::{Prefix, Route, to_cover, way_to};

/// One change often comes with others.
const PAUSE: Duration = Duration::from_millis(50);
/// Windows doesn't tell when an adapter gets other DNS servers. After a change, they come within seconds. So Doorman looks
/// again so often, once each second.
const MORE_LOOKS: u32 = 5;

pub struct Ways {
    luid: u64,
    index: u32,
    /// Only what goes there passes Doorman, for a test next to other traffic. Everything does if this is empty.
    only: Vec<Prefix>,
    others: RwLock<Vec<Route>>,
    /// The servers that Windows asks for the addresses of sites.
    servers: Mutex<Vec<IpAddr>>,
}

impl Ways {
    pub fn new(luid: u64, only: Vec<Prefix>) -> io::Result<Self> {
        Ok(Self { luid, index: network::index(luid)?, only, others: RwLock::default(), servers: Mutex::default() })
    }

    /// The routes of all adapters but Doorman's, as they are now.
    pub fn others(&self) -> io::Result<Vec<Route>> {
        Ok(network::routes()?.into_iter().filter(|route| route.interface != self.index).collect())
    }

    /// The adapter that a connection would take without Doorman. None if there is no way.
    pub fn to(&self, address: IpAddr) -> Option<u32> {
        way_to(&self.others.read().unwrap(), address)
    }

    pub fn update(&self) -> io::Result<()> {
        self.update_routes()?;
        if self.only.is_empty() { self.update_servers() } else { Ok(()) }
    }

    fn update_servers(&self) -> io::Result<()> {
        let somewhere = ["192.0.2.1", "2001:db8::1"].map(|address| address.parse().expect("this is an address"));
        let mut servers = Vec::new();
        for index in somewhere.into_iter().filter_map(|address| self.to(address)) {
            servers.extend(names::servers(index)?);
        }
        servers.sort();
        servers.dedup();
        let mut before = self.servers.lock().unwrap();
        if *before != servers {
            names::set_servers(self.luid, &servers)?;
            *before = servers;
        }
        Ok(())
    }

    fn update_routes(&self) -> io::Result<()> {
        let (own, others): (Vec<Route>, Vec<Route>) =
            network::routes()?.into_iter().partition(|route| route.interface == self.index);
        let wanted = if self.only.is_empty() { to_cover(&others) } else { self.only.clone() };
        if *self.others.read().unwrap() == others && wanted.iter().all(|it| own.iter().any(|own| own.prefix == *it)) {
            return Ok(());
        }
        *self.others.write().unwrap() = others;
        for prefix in &wanted {
            if !own.iter().any(|route| route.prefix == *prefix) {
                network::add_route(self.luid, *prefix)?;
            }
        }
        // Such as when a VPN ends, or a network has no IPv6 any more.
        for route in own.iter().filter(|route| !route.is_own_network && !wanted.contains(&route.prefix)) {
            network::remove_route(self.luid, route.prefix)?;
        }
        Ok(())
    }

    /// Updates the routes after each change, until the event `stop`. The guard has to know the ways of the others, too.
    pub fn follow(&self, stop: HANDLE, guard: &mut Guard) -> io::Result<()> {
        let changes = Changes::new()?;
        let mut looks = MORE_LOOKS;
        loop {
            if let Err(error) = self.update().and_then(|()| guard.update(&self.others.read().unwrap())) {
                // In the middle of a change, a route can be gone again before Doorman has used it.
                log!("problem\tcan’t follow the networks: {error}");
                looks = looks.max(1);
            }
            let time = if looks > 0 { 1000 } else { INFINITE };
            // SAFETY: both events are open.
            match unsafe { WaitForMultipleObjects(2, [stop, changes.event].as_ptr(), 0, time) } {
                WAIT_OBJECT_0 => return Ok(()),
                WAIT_TIMEOUT => looks -= 1,
                _ => {
                    thread::sleep(PAUSE);
                    looks = MORE_LOOKS;
                }
            }
        }
    }
}

/// Sets its event when a route or an adapter changes.
struct Changes {
    event: HANDLE,
    notifications: [HANDLE; 2],
}

impl Changes {
    fn new() -> io::Result<Self> {
        // SAFETY: an event without a name. It stays open until the notifications have ended.
        unsafe {
            let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut changes = Self { event, notifications: [ptr::null_mut(); 2] };
            let [routes, adapters] = &mut changes.notifications;
            check(NotifyRouteChange2(AF_UNSPEC, Some(on_route), event, false, routes))?;
            check(NotifyIpInterfaceChange(AF_UNSPEC, Some(on_adapter), event, false, adapters))?;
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
