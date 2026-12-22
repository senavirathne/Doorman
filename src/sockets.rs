//! Reads the kernel's table of TCP sockets, `sysctl net.inet.tcp.pcblist_n`, as netstat does.
//!
//! The table is a header, then a series of records for each socket, then the header again. A record
//! starts with its length and kind and is padded to 8 bytes. The offsets come from `struct xinpcb_n`
//! and `struct xsocket_n` in xnu, and are the same from macOS 13 to 26.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const HEADER_LENGTH: usize = 24;
const SOCKET: u32 = 0x01;
const INTERNET: u32 = 0x10;
const IS_IPV4: u8 = 0x1;

/// A TCP socket and the process that uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub process: i32,
    /// The process that a system helper such as nsurlsessiond opened the socket for.
    pub acting_for: Option<i32>,
}

pub fn sockets(table: &[u8]) -> Vec<Socket> {
    let mut sockets = Vec::new();
    let mut ends = None;
    for (kind, record) in records(table) {
        match kind {
            INTERNET => ends = read_ends(record),
            SOCKET => sockets.extend(ends.take().and_then(|ends| read_socket(record, ends))),
            _ => {}
        }
    }
    sockets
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
    let end = |port, address| {
        let port = u16::from_be_bytes(field(record, port)?);
        let address: IpAddr = if version & IS_IPV4 != 0 {
            Ipv4Addr::from(field::<4>(record, address + 12)?).into()
        } else {
            Ipv6Addr::from(field::<16>(record, address)?).into()
        };
        Some(SocketAddr::new(address, port))
    };
    let (remote, local) = (end(16, 48)?, end(18, 64)?);
    Some((local, remote))
}

fn read_socket(record: &[u8], (local, remote): (SocketAddr, SocketAddr)) -> Option<Socket> {
    let process = i32::from_ne_bytes(field(record, 68)?);
    let effective = i32::from_ne_bytes(field(record, 72)?);
    Some(Socket { local, remote, process, acting_for: (effective > 0 && effective != process).then_some(effective) })
}

fn field<const LENGTH: usize>(record: &[u8], offset: usize) -> Option<[u8; LENGTH]> {
    record.get(offset..)?.first_chunk().copied()
}
