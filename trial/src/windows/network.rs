//! The addresses of the adapters, and the routes between them.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::mem;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::os::windows::io::{AsRawSocket, AsSocket};
use std::ptr;
use std::slice;
use std::thread;
use std::time::{Duration, Instant};

use socket2::{Domain, Socket, Type};
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, ERROR_OBJECT_ALREADY_EXISTS};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToIndex, CreateIpForwardEntry2, CreateUnicastIpAddressEntry,
    DeleteIpForwardEntry2, FreeMibTable, GetIfEntry2, GetIpForwardTable2, GetIpInterfaceEntry, GetIpInterfaceTable,
    GetUnicastIpAddressTable, InitializeIpForwardEntry, InitializeIpInterfaceEntry, InitializeUnicastIpAddressEntry,
    MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW, MIB_IPINTERFACE_TABLE,
    MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE, SetIpInterfaceEntry,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IpDadStateDeprecated,
    IpDadStatePreferred, RouteProtocolLocal, RouterDiscoveryDisabled, SIO_TCP_INFO, SOCKADDR_INET, TCP_INFO_v0,
    WSAIoctl, setsockopt,
};

use super::filter::number;
use super::{check, wide};
use crate::others::Exit;
use crate::routes::{Prefix, Route};

/// Gives an adapter its addresses. Those it had before are gone, because it is new.
pub fn set_up(luid: u64, addresses: &[Prefix], own: &[IpAddr], mtu: u32) -> io::Result<()> {
    for (prefix, &address) in addresses.iter().zip(own) {
        set_up_family(luid, address.is_ipv4(), mtu)?;
        // SAFETY: Windows fills the row, and only reads it afterwards.
        unsafe {
            let mut row: MIB_UNICASTIPADDRESS_ROW = mem::zeroed();
            InitializeUnicastIpAddressEntry(&mut row);
            row.InterfaceLuid = NET_LUID_LH { Value: luid };
            row.Address = to_windows(address);
            row.OnLinkPrefixLength = prefix.length();
            row.DadState = IpDadStatePreferred; // nobody else can have it
            check(CreateUnicastIpAddressEntry(&row))?;
        }
    }
    Ok(())
}

/// IPv4 and IPv6 have settings of their own. Windows takes a moment until a new adapter has them.
fn set_up_family(luid: u64, is_ipv4: bool, mtu: u32) -> io::Result<()> {
    let start = Instant::now();
    loop {
        // SAFETY: Windows reads and fills the row.
        let result = unsafe {
            let mut row: MIB_IPINTERFACE_ROW = mem::zeroed();
            InitializeIpInterfaceEntry(&mut row);
            row.Family = if is_ipv4 { AF_INET } else { AF_INET6 };
            row.InterfaceLuid = NET_LUID_LH { Value: luid };
            match GetIpInterfaceEntry(&mut row) {
                0 => {
                    row.SitePrefixLength = 0; // anything else is refused for IPv4
                    row.UseAutomaticMetric = false;
                    row.Metric = 0;
                    row.NlMtu = mtu;
                    row.DadTransmits = 0;
                    row.RouterDiscoveryBehavior = RouterDiscoveryDisabled;
                    SetIpInterfaceEntry(&mut row)
                }
                error => error,
            }
        };
        if result != ERROR_NOT_FOUND || start.elapsed() > Duration::from_secs(5) {
            return check(result);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Leads there through an adapter, and through a router if there is one. The route is there as long as the adapter.
pub fn add_route(prefix: Prefix, interface: u32, router: Option<IpAddr>) -> io::Result<()> {
    // SAFETY: Windows only reads the row.
    let result = unsafe { CreateIpForwardEntry2(&row(prefix, interface, router)) };
    if result == ERROR_OBJECT_ALREADY_EXISTS { Ok(()) } else { check(result) }
}

pub fn remove_route(prefix: Prefix, interface: u32, router: Option<IpAddr>) -> io::Result<()> {
    // SAFETY: Windows only reads the row.
    let result = unsafe { DeleteIpForwardEntry2(&row(prefix, interface, router)) };
    if result == ERROR_NOT_FOUND { Ok(()) } else { check(result) }
}

fn row(prefix: Prefix, interface: u32, router: Option<IpAddr>) -> MIB_IPFORWARD_ROW2 {
    // SAFETY: the empty row is valid, and Windows fills it.
    unsafe {
        let mut row: MIB_IPFORWARD_ROW2 = mem::zeroed();
        InitializeIpForwardEntry(&mut row);
        row.InterfaceIndex = interface;
        row.DestinationPrefix.Prefix = to_windows(prefix.address());
        row.DestinationPrefix.PrefixLength = prefix.length();
        match router {
            Some(router) => row.NextHop = to_windows(router),
            None => row.NextHop.si_family = row.DestinationPrefix.Prefix.si_family,
        }
        row.Metric = 0;
        row
    }
}

/// How Windows uses a connected adapter.
pub struct Adapter {
    /// Windows likes the one with the lowest number best.
    pub metric: u32,
    /// Whether Windows ignores its way to the internet.
    ignores_default_routes: bool,
}

/// The connected adapters by number, each for IPv4 (true) and IPv6 (false).
pub fn adapters() -> io::Result<HashMap<(u32, bool), Adapter>> {
    let mut interfaces: *mut MIB_IPINTERFACE_TABLE = ptr::null_mut();
    // SAFETY: Windows hands over a table with so many rows, and they are copied before it takes them back.
    unsafe {
        check(GetIpInterfaceTable(AF_UNSPEC, &mut interfaces))?;
        let rows = slice::from_raw_parts((*interfaces).Table.as_ptr(), (*interfaces).NumEntries as usize);
        let connected = rows.iter().filter(|row| row.Connected);
        let adapters = connected.map(|row| {
            let adapter = Adapter { metric: row.Metric, ignores_default_routes: row.DisableDefaultRoutes };
            ((row.InterfaceIndex, row.Family == AF_INET), adapter)
        });
        let adapters = adapters.collect();
        FreeMibTable(interfaces.cast());
        Ok(adapters)
    }
}

/// The adapters that have an address now, for IPv4 or IPv6. A new address can only be used after a moment, when Windows is
/// sure that nobody else has it. An address that only counts on one cable isn't enough.
fn usable() -> io::Result<HashSet<(u32, bool)>> {
    let mut addresses: *mut MIB_UNICASTIPADDRESS_TABLE = ptr::null_mut();
    // SAFETY: Windows hands over a table with so many rows, and they are copied before it takes them back.
    unsafe {
        check(GetUnicastIpAddressTable(AF_UNSPEC, &mut addresses))?;
        let rows = slice::from_raw_parts((*addresses).Table.as_ptr(), (*addresses).NumEntries as usize);
        let usable = rows.iter().filter_map(|row| {
            let address = from_windows(&row.Address)?;
            let is_far_reaching = !matches!(address, IpAddr::V6(address) if address.is_unicast_link_local());
            let is_ready = [IpDadStatePreferred, IpDadStateDeprecated].contains(&row.DadState);
            (is_ready && is_far_reaching).then_some((row.InterfaceIndex, address.is_ipv4()))
        });
        let usable = usable.collect();
        FreeMibTable(addresses.cast());
        Ok(usable)
    }
}

pub fn index(luid: u64) -> io::Result<u32> {
    let mut index = 0;
    // SAFETY: Windows fills the index.
    check(unsafe { ConvertInterfaceLuidToIndex(&NET_LUID_LH { Value: luid }, &mut index) })?;
    Ok(index)
}

/// The routes of all adapters that are connected.
pub fn routes() -> io::Result<Vec<Route>> {
    let (usable, adapters) = (usable()?, adapters()?);
    let mut routes: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    // SAFETY: Windows hands over a table with so many rows, and they are copied before it takes them back.
    unsafe {
        check(GetIpForwardTable2(AF_UNSPEC, &mut routes))?;
        let rows = slice::from_raw_parts((*routes).Table.as_ptr(), (*routes).NumEntries as usize);
        let all = rows.iter().filter_map(|row| {
            let address = from_windows(&row.DestinationPrefix.Prefix)?;
            if !usable.contains(&(row.InterfaceIndex, address.is_ipv4())) {
                return None;
            }
            let adapter = adapters.get(&(row.InterfaceIndex, address.is_ipv4()))?;
            let prefix = Prefix::new(address, row.DestinationPrefix.PrefixLength)?;
            Some(Route {
                prefix,
                interface: row.InterfaceIndex,
                metric: row.Metric + adapter.metric,
                is_own_network: row.Protocol == RouteProtocolLocal,
                is_ignored: prefix.length() == 0 && adapter.ignores_default_routes,
                router: from_windows(&row.NextHop).filter(|router| !router.is_unspecified()),
            })
        });
        let all = all.collect();
        FreeMibTable(routes.cast());
        Ok(all)
    }
}

/// Has the socket use this adapter, whatever the routes of the others say.
pub fn use_interface(socket: &impl AsSocket, is_ipv4: bool, index: u32) -> io::Result<()> {
    // Windows wants the number for IPv4 in the order of the network.
    let (level, option, value) =
        if is_ipv4 { (IPPROTO_IP, IP_UNICAST_IF, index.to_be()) } else { (IPPROTO_IPV6, IPV6_UNICAST_IF, index) };
    let socket = socket.as_socket().as_raw_socket() as usize;
    // SAFETY: the value lives longer than the call.
    let result = unsafe { setsockopt(socket, level, option, (&raw const value).cast(), mem::size_of::<u32>() as i32) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Connects through this adapter, sends the first bytes, and waits for that.
pub fn connect(server: SocketAddr, index: u32, first: &[u8]) -> io::Result<TcpStream> {
    let socket = Socket::new(Domain::for_address(server), Type::STREAM, None)?;
    use_interface(&socket, server.is_ipv4(), index)?;
    socket.connect(&server.into())?;
    socket.set_tcp_nodelay(true)?; // the app has its own way to collect small amounts
    let mut connection = TcpStream::from(socket);
    connection.write_all(first)?;
    Ok(connection)
}

/// How a connection has done, for the log: how often TCP had to wait for a timeout, and how much this side has sent again.
pub fn story(connection: &impl AsSocket) -> String {
    let socket = connection.as_socket().as_raw_socket() as usize;
    let (version, mut size) = (0_u32, 0);
    let mut info = TCP_INFO_v0::default();
    // SAFETY: both values live longer than the call, and the size belongs to this version of the structure.
    let result = unsafe {
        WSAIoctl(
            socket,
            SIO_TCP_INFO,
            (&raw const version).cast(),
            mem::size_of::<u32>() as u32,
            (&raw mut info).cast(),
            mem::size_of::<TCP_INFO_v0>() as u32,
            &mut size,
            ptr::null_mut(),
            None,
        )
    };
    if result != 0 {
        return "unknown".into();
    }
    format!(
        "{} timeouts, {} times quickly again, {} kB again of {} kB, {} kB out of order, {:.1} ms",
        info.TimeoutEpisodes,
        info.FastRetrans,
        info.BytesRetrans / 1000,
        info.BytesOut / 1000,
        info.BytesReordered / 1000,
        f64::from(info.RttUs) / 1000.0
    )
}

/// What filters can ask about an adapter, and its own number (GUID). Which profile it has is still open.
pub fn adapter(index: u32) -> io::Result<(Exit, u128)> {
    // SAFETY: the empty row is valid. Windows finds the adapter by the index, and fills the rest.
    let row = unsafe {
        let mut row: MIB_IF_ROW2 = mem::zeroed();
        row.InterfaceIndex = index;
        check(GetIfEntry2(&mut row))?;
        row
    };
    // SAFETY: all of its members are the same number.
    let luid = unsafe { row.InterfaceLuid.Value };
    let exit = Exit { luid, index, kind: row.Type, tunnel: row.TunnelType as u32, profile: 0 };
    Ok((exit, number(&row.InterfaceGuid)))
}

/// The number (LUID) of the adapter with this name.
pub fn named(name: &str) -> io::Result<u64> {
    let mut luid = NET_LUID_LH { Value: 0 };
    // SAFETY: the name ends with a 0, and Windows fills the number.
    unsafe {
        check(ConvertInterfaceAliasToLuid(wide(name).as_ptr(), &mut luid))?;
        Ok(luid.Value)
    }
}

/// Whether somebody blocks connections to this server, such as a kill switch. Then Windows refuses them at once.
pub fn is_refused(server: SocketAddr) -> bool {
    let result = TcpStream::connect_timeout(&server, Duration::from_millis(10));
    result.is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

fn to_windows(address: IpAddr) -> SOCKADDR_INET {
    let address = socket2::SockAddr::from(SocketAddr::new(address, 0));
    // SAFETY: an address of either family fits, and the rest stays 0.
    unsafe {
        let mut result: SOCKADDR_INET = mem::zeroed();
        ptr::copy_nonoverlapping(address.as_ptr().cast::<u8>(), (&raw mut result).cast(), address.len() as usize);
        result
    }
}

fn from_windows(address: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which of them it is.
    unsafe {
        match address.si_family {
            AF_INET => Some(IpAddr::V4(u32::from_be(address.Ipv4.sin_addr.S_un.S_addr).into())),
            AF_INET6 => Some(IpAddr::V6(address.Ipv6.sin6_addr.u.Byte.into())),
            _ => None,
        }
    }
}
