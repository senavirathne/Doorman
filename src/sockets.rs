//! Reads the kernel's tables of sockets, `sysctl net.inet.tcp.pcblist_n` and the one for UDP, as netstat does.
//!
//! A table is a header, then a series of records for each socket, then the header again. A record
//! starts with its length and kind and is padded to 8 bytes. The offsets come from `struct xinpcb_n`,
//! `struct xsocket_n` and `struct xtcpcb_n` in xnu, and are the same from macOS 13 to 26.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::Range;

const HEADER_LENGTH: usize = 24;
const SOCKET: u32 = 0x01;
const INTERNET: u32 = 0x10;
const TCP: u32 = 0x20;
const IS_IPV4: u8 = 0x1;
/// From TCPS_ESTABLISHED until TCPS_TIME_WAIT, when both ends have closed it.
const OPEN: Range<i32> = 4..10;

/// A socket and the process that uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub process: i32,
    /// The process that a system helper such as nsurlsessiond opened the socket for.
    pub acting_for: Option<i32>,
    /// Whether it is a TCP connection that can carry data.
    pub is_open: bool,
}

pub fn sockets(table: &[u8]) -> Vec<Socket> {
    let mut sockets: Vec<Socket> = Vec::new();
    let mut ends = None;
    for (kind, record) in records(table) {
        match kind {
            INTERNET => ends = read_ends(record),
            SOCKET => sockets.extend(ends.take().and_then(|ends| read_socket(record, ends))),
            TCP => {
                if let (Some(socket), Some(state)) = (sockets.last_mut(), field(record, 36)) {
                    socket.is_open = OPEN.contains(&i32::from_ne_bytes(state));
                }
            }
            _ => {}
        }
    }
    sockets
}

/// The socket that sends from one end to the other. One that isn't connected can send to any address, and can also be open
/// at each of this Mac's own. The others say more.
pub fn sender(sockets: &[Socket], local: SocketAddr, remote: SocketAddr) -> Option<&Socket> {
    let is_open = |end: SocketAddr| end.ip().is_unspecified();
    let fits = |socket: &&Socket| {
        socket.local.port() == local.port()
            && (is_open(socket.local) || socket.local == local)
            && (is_open(socket.remote) || socket.remote == remote)
    };
    sockets.iter().filter(fits).max_by_key(|socket| (!is_open(socket.remote), !is_open(socket.local)))
}

/// The connections that apps have opened while Doorman wasn't running, such as during an update. They go past it, because
/// pf only sends it new ones. Those are known to pf, each by this Mac's end and the other one.
pub fn older_connections<'a>(
    sockets: &'a [Socket],
    known: &HashSet<(SocketAddr, SocketAddr)>,
) -> impl Iterator<Item = &'a Socket> {
    let listens = |socket: &&Socket| socket.remote.port() == 0;
    let ports: HashSet<u16> = sockets.iter().filter(listens).map(|socket| socket.local.port()).collect();
    let stays_here = |socket: &Socket| socket.remote.ip().is_loopback() || socket.remote.ip() == socket.local.ip();
    // Doorman leaves those to devices nearby alone.
    let is_link_local =
        |socket: &Socket| matches!(socket.remote.ip(), IpAddr::V6(address) if address.is_unicast_link_local());
    sockets.iter().filter(move |socket| {
        let comes_in = ports.contains(&socket.local.port());
        let is_known = known.contains(&(socket.local, socket.remote));
        socket.is_open && !is_known && !comes_in && !stays_here(socket) && !is_link_local(socket)
    })
}

fn records(table: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut rest = table.get(HEADER_LENGTH..).unwrap_or_default();
    std::iter::from_fn(move || {
        let length = u32::from_ne_bytes(field(rest, 0)?) as usize;
        let kind = u32::from_ne_bytes(field(rest, 4)?);
        if length <= HEADER_LENGTH {
            return None;
        }
        let record = rest.get(..length)?;
        rest = rest.get(length.next_multiple_of(8)..).unwrap_or_default();
        Some((kind, record))
    })
}

fn read_ends(record: &[u8]) -> Option<(SocketAddr, SocketAddr)> {
    let [version] = field(record, 44)?;
    let is_v4 = version & IS_IPV4 != 0;
    // An IPv4 address is at the end of the space for one of IPv6.
    let end = |port, address| end(record, port, if is_v4 { address + 12 } else { address }, is_v4);
    let (remote, local) = (end(16, 48)?, end(18, 64)?);
    Some((local, remote))
}

/// Reads a port and an address at these offsets.
pub(crate) fn end(record: &[u8], port: usize, address: usize, is_v4: bool) -> Option<SocketAddr> {
    let port = u16::from_be_bytes(field(record, port)?);
    let address: IpAddr = if is_v4 {
        Ipv4Addr::from(field::<4>(record, address)?).into()
    } else {
        Ipv6Addr::from(field::<16>(record, address)?).into()
    };
    Some(SocketAddr::new(address, port))
}

fn read_socket(record: &[u8], (local, remote): (SocketAddr, SocketAddr)) -> Option<Socket> {
    let process = i32::from_ne_bytes(field(record, 68)?);
    let effective = i32::from_ne_bytes(field(record, 72)?);
    let acting_for = (effective > 0 && effective != process).then_some(effective);
    Some(Socket { local, remote, process, acting_for, is_open: false })
}

pub(crate) fn field<const LENGTH: usize>(record: &[u8], offset: usize) -> Option<[u8; LENGTH]> {
    record.get(offset..)?.first_chunk().copied()
}
