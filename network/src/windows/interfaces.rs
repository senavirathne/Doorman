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
    GetIpNetEntry2, GetUnicastIpAddressTable, InitializeIpForwardEntry, InitializeIpInterfaceEntry,
    InitializeUnicastIpAddressEntry, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW,
    MIB_IPINTERFACE_TABLE, MIB_IPNET_ROW2, MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE, SetIpInterfaceEntry,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IpDadStateDeprecated,
    IpDadStatePreferred, RouteProtocolLocal, RouterDiscoveryDisabled, SOCKADDR_INET, setsockopt,
};

use super::filter::number;
use super::{check, wide};
use crate::others::Exit;
use crate::routes::{Prefix, Route};

/// Windows' own adapter for what stays on this PC. It has this number everywhere.
const WITHIN_THIS_PC: u32 = 1;
/// Doorman knows its dead ends by this. Nobody else has a reason for just this number.
const METRIC_OF_DEAD_END: u32 = 9_998;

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
pub fn add_route(prefix: Prefix, interface: u32, router: Option<IpAddr>, metric: u32) -> io::Result<()> {
    let mut row = row(prefix, interface, router);
    row.Metric = metric;
    // SAFETY: Windows only reads the row.
    let result = unsafe { CreateIpForwardEntry2(&row) };
    if result == ERROR_OBJECT_ALREADY_EXISTS { Ok(()) } else { check(result) }
}

pub fn remove_route(prefix: Prefix, interface: u32, router: Option<IpAddr>) -> io::Result<()> {
    // SAFETY: Windows only reads the row.
    let result = unsafe { DeleteIpForwardEntry2(&row(prefix, interface, router)) };
    if result == ERROR_NOT_FOUND { Ok(()) } else { check(result) }
}

/// From now on, what goes there gets nowhere, unless there is a better route. This stays when the program ends, whatever the
/// reason, until Windows starts again.
pub fn add_dead_end(prefix: Prefix) -> io::Result<()> {
    add_route(prefix, WITHIN_THIS_PC, None, METRIC_OF_DEAD_END)
}

pub fn remove_dead_end(prefix: Prefix) -> io::Result<()> {
    remove_route(prefix, WITHIN_THIS_PC, None)
}

pub fn dead_ends() -> io::Result<Vec<Prefix>> {
    let prefix = |row: &MIB_IPFORWARD_ROW2| {
        let of_windows = row.DestinationPrefix;
        Prefix::new(from_windows(&of_windows.Prefix)?, of_windows.PrefixLength).filter(|_| is_dead_end(row))
    };
    rows(|rows| rows.iter().filter_map(prefix).collect())
}

fn is_dead_end(row: &MIB_IPFORWARD_ROW2) -> bool {
    row.InterfaceIndex == WITHIN_THIS_PC && row.Metric == METRIC_OF_DEAD_END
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
        row
    }
}

/// How Windows uses a connected adapter.
pub struct Adapter {
    /// Windows likes the one with the lowest number best.
    pub metric: u32,
    /// Whether Windows ignores its way to the internet.
    ignores_default_routes: bool,
    /// Whether what a program sends from its address can leave through others ("weak host model").
    is_weak: bool,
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
            let adapter = Adapter {
                metric: row.Metric,
                ignores_default_routes: row.DisableDefaultRoutes,
                is_weak: row.ForwardingEnabled || row.WeakHostSend,
            };
            ((row.InterfaceIndex, row.Family == AF_INET), adapter)
        });
        let adapters = adapters.collect();
        FreeMibTable(interfaces.cast());
        Ok(adapters)
    }
}

/// The adapters that have an address now, for IPv4 or IPv6. An address that only counts on one cable isn't enough.
fn usable() -> io::Result<HashSet<(u32, bool)>> {
    let is_far_reaching = |address: &IpAddr| !matches!(address, IpAddr::V6(it) if it.is_unicast_link_local());
    let addresses = own_addresses()?.into_iter().filter(|(_, address)| is_far_reaching(address));
    Ok(addresses.map(|(adapter, address)| (adapter, address.is_ipv4())).collect())
}

/// The addresses of this PC, each with the number of its adapter. A new one can only be used after a moment, when Windows is
/// sure that nobody else has it.
pub fn own_addresses() -> io::Result<Vec<(u32, IpAddr)>> {
    let mut addresses: *mut MIB_UNICASTIPADDRESS_TABLE = ptr::null_mut();
    // SAFETY: Windows hands over a table with so many rows, and they are copied before it takes them back.
    unsafe {
        check(GetUnicastIpAddressTable(AF_UNSPEC, &mut addresses))?;
        let rows = slice::from_raw_parts((*addresses).Table.as_ptr(), (*addresses).NumEntries as usize);
        let usable = rows.iter().filter(|row| [IpDadStatePreferred, IpDadStateDeprecated].contains(&row.DadState));
        let usable = usable.filter_map(|row| Some((row.InterfaceIndex, from_windows(&row.Address)?))).collect();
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

/// The routes of all adapters that are connected, without the dead ends.
pub fn routes() -> io::Result<Vec<Route>> {
    let (usable, adapters) = (usable()?, adapters()?);
    let route = |row: &MIB_IPFORWARD_ROW2| {
        let address = from_windows(&row.DestinationPrefix.Prefix)?;
        if !usable.contains(&(row.InterfaceIndex, address.is_ipv4())) || is_dead_end(row) {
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
            is_weak: adapter.is_weak,
            router: from_windows(&row.NextHop).filter(|router| !router.is_unspecified()),
        })
    };
    rows(|rows| rows.iter().filter_map(route).collect())
}

/// All routes, the way that Windows has them.
fn rows<T>(read: impl FnOnce(&[MIB_IPFORWARD_ROW2]) -> T) -> io::Result<T> {
    let mut table: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    // SAFETY: Windows hands over a table with so many rows, and takes it back after somebody has read them.
    unsafe {
        check(GetIpForwardTable2(AF_UNSPEC, &mut table))?;
        let result = read(slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize));
        FreeMibTable(table.cast());
        Ok(result)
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

/// The number that the network card of a device nearby has. None if this PC hasn't talked to it lately.
pub fn card_of(device: IpAddr, interface: u32) -> Option<[u8; 6]> {
    // SAFETY: the empty row is valid. Windows finds the device by its address, and fills the rest.
    let row = unsafe {
        let mut row: MIB_IPNET_ROW2 = mem::zeroed();
        row.Address = to_windows(device);
        row.InterfaceIndex = interface;
        check(GetIpNetEntry2(&mut row)).ok()?;
        row
    };
    let card = *row.PhysicalAddress.first_chunk()?;
    (row.PhysicalAddressLength == 6 && card != [0; 6]).then_some(card)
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
