//! Reads the packets that pass a network adapter, gives them other ends, and writes new ones.

use std::net::{IpAddr, SocketAddr};

const TCP: u8 = 6;
const UDP: u8 = 17;

const IPV4_HEADER: usize = 20;
const IPV6_HEADER: usize = 40;
const UDP_HEADER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ends {
    pub source: SocketAddr,
    pub destination: SocketAddr,
}

impl Ends {
    /// The ends of the answers.
    pub fn reversed(self) -> Self {
        Self { source: self.destination, destination: self.source }
    }
}

/// A whole packet of TCP or UDP.
pub struct Packet<'a> {
    bytes: &'a mut [u8],
    protocol: Protocol,
    /// Where the header of TCP or UDP begins.
    start: usize,
}

impl<'a> Packet<'a> {
    /// None for anything else, such as a part of a packet.
    pub fn read(bytes: &'a mut [u8]) -> Option<Self> {
        let number = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        let (protocol, start, length) = match bytes.first()? >> 4 {
            4 => {
                let is_part = number(6)? & 0x3fff != 0; // more parts follow, or this isn't the first
                let start = usize::from(bytes[0] & 0x0f) * 4;
                if is_part || start < IPV4_HEADER {
                    return None;
                }
                (*bytes.get(9)?, start, number(2)?.into())
            }
            6 => (*bytes.get(6)?, IPV6_HEADER, IPV6_HEADER + usize::from(number(4)?)),
            _ => return None,
        };
        let packet = match protocol {
            TCP => Self { bytes: bytes.get_mut(..length)?, protocol: Protocol::Tcp, start },
            UDP => Self { bytes: bytes.get_mut(..length)?, protocol: Protocol::Udp, start },
            _ => return None,
        };
        packet.payload_start().is_some_and(|start| start <= length).then_some(packet)
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    pub fn ends(&self) -> Ends {
        let (source, destination) = self.bytes[self.addresses()].split_at(self.addresses().len() / 2);
        let ports = &self.bytes[self.start..];
        let end = |address: &[u8], port: &[u8]| {
            let address: IpAddr = match <[u8; 4]>::try_from(address) {
                Ok(address) => address.into(),
                Err(_) => <[u8; 16]>::try_from(address).expect("the header has room for two addresses").into(),
            };
            SocketAddr::new(address, u16::from_be_bytes([port[0], port[1]]))
        };
        Ends { source: end(source, &ports[..2]), destination: end(destination, &ports[2..4]) }
    }

    /// Whether an app begins a connection with this packet.
    pub fn is_first(&self) -> bool {
        const SYN: u8 = 0x02;
        const ACK: u8 = 0x10;
        self.protocol == Protocol::Tcp && self.bytes[self.start + 13] & (SYN | ACK) == SYN
    }

    pub fn payload(&self) -> &[u8] {
        &self.bytes[self.payload_start().expect("the packet is whole")..]
    }

    /// Both have to be of the same family as before.
    pub fn readdress(&mut self, ends: Ends) {
        let addresses = self.addresses();
        let ports = self.start..self.start + 4;
        let before = Sum::of(&self.bytes[addresses.clone()]);
        let ports_before = Sum::of(&self.bytes[ports.clone()]);
        write_addresses(&mut self.bytes[addresses.clone()], ends);
        self.bytes[ports.clone()].copy_from_slice(&port_bytes(ends));
        let after = Sum::of(&self.bytes[addresses]);
        let ports_after = Sum::of(&self.bytes[ports]);

        if ends.source.is_ipv4() {
            self.correct(10, before, after);
        }
        match self.protocol {
            Protocol::Tcp => self.correct(self.start + 16, before.and(ports_before), after.and(ports_after)),
            Protocol::Udp if self.bytes[self.start + 6..self.start + 8] == [0, 0] => (), // it has no checksum
            Protocol::Udp => {
                self.correct(self.start + 6, before.and(ports_before), after.and(ports_after));
                never_zero(&mut self.bytes[self.start + 6..self.start + 8]);
            }
        }
    }

    /// Works out a checksum anew from what has changed (RFC 1624). That takes as long for a small packet as for a large one.
    fn correct(&mut self, at: usize, before: Sum, after: Sum) {
        let checksum = u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        let sum = Sum(u32::from(!checksum)).and(Sum(u32::from(!before.folded()))).and(after);
        self.bytes[at..at + 2].copy_from_slice(&sum.checksum());
    }

    fn addresses(&self) -> std::ops::Range<usize> {
        if self.bytes[0] >> 4 == 4 { 12..20 } else { 8..40 }
    }

    /// None if the header of TCP ends too early, or isn't there.
    fn payload_start(&self) -> Option<usize> {
        const LEAST: usize = 20;
        let header = match self.protocol {
            Protocol::Udp => UDP_HEADER,
            Protocol::Tcp => usize::from(self.bytes.get(self.start + 12)? >> 4) * 4,
        };
        (self.protocol == Protocol::Udp || header >= LEAST).then_some(self.start + header)
    }
}

/// How long a packet of UDP with so much in it is.
pub fn udp_length(ends: Ends, payload: usize) -> usize {
    let header = if ends.source.is_ipv4() { IPV4_HEADER } else { IPV6_HEADER };
    header + UDP_HEADER + payload
}

/// Fills all of the bytes, which have to be as many as `udp_length` says.
pub fn write_udp(bytes: &mut [u8], ends: Ends, payload: &[u8]) {
    const LIVES: u8 = 64; // so many routers may pass it on
    let total = bytes.len() as u16;
    let length = (UDP_HEADER + payload.len()) as u16;
    let (header, rest) = bytes.split_at_mut(udp_length(ends, 0) - UDP_HEADER);
    header.fill(0);
    let addresses = if ends.source.is_ipv4() {
        header[0] = 0x45;
        header[2..4].copy_from_slice(&total.to_be_bytes());
        header[6] = 0x40; // nobody may split it
        header[8] = LIVES;
        header[9] = UDP;
        write_addresses(&mut header[12..20], ends);
        let checksum = Sum::of(header).checksum();
        header[10..12].copy_from_slice(&checksum);
        &header[12..20]
    } else {
        header[0] = 0x60;
        header[4..6].copy_from_slice(&length.to_be_bytes());
        header[6] = UDP;
        header[7] = LIVES;
        write_addresses(&mut header[8..40], ends);
        &header[8..40]
    };
    rest[..4].copy_from_slice(&port_bytes(ends));
    rest[4..6].copy_from_slice(&length.to_be_bytes());
    rest[6..8].fill(0);
    rest[UDP_HEADER..].copy_from_slice(payload);
    let checksum = Sum::of(addresses).and(Sum(u32::from(UDP) + u32::from(length))).and(Sum::of(rest)).checksum();
    rest[6..8].copy_from_slice(&checksum);
    never_zero(&mut rest[6..8]);
}

fn write_addresses(bytes: &mut [u8], ends: Ends) {
    let (source, destination) = bytes.split_at_mut(bytes.len() / 2);
    for (bytes, end) in [(source, ends.source), (destination, ends.destination)] {
        match end.ip() {
            IpAddr::V4(address) => bytes.copy_from_slice(&address.octets()),
            IpAddr::V6(address) => bytes.copy_from_slice(&address.octets()),
        }
    }
}

fn port_bytes(ends: Ends) -> [u8; 4] {
    let ([a, b], [c, d]) = (ends.source.port().to_be_bytes(), ends.destination.port().to_be_bytes());
    [a, b, c, d]
}

/// In UDP, 0 would say that there is no checksum. This one means the same, and says that there is one.
fn never_zero(checksum: &mut [u8]) {
    if checksum == [0, 0] {
        checksum.fill(0xff);
    }
}

/// What the checksums of IP are made of (RFC 1071).
#[derive(Clone, Copy)]
pub(crate) struct Sum(pub(crate) u32);

impl Sum {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let mut pairs = bytes.chunks_exact(2);
        // At most 65,535 bytes, so this has room for all.
        let sum: u32 = pairs.by_ref().map(|pair| u32::from(u16::from_be_bytes([pair[0], pair[1]]))).sum();
        Self(sum + pairs.remainder().first().map_or(0, |&last| u32::from(last) << 8))
    }

    pub(crate) fn and(self, other: Self) -> Self {
        Self(u32::from(self.folded()) + u32::from(other.folded()))
    }

    fn folded(self) -> u16 {
        let sum = (self.0 >> 16) + (self.0 & 0xffff);
        ((sum >> 16) + (sum & 0xffff)) as u16
    }

    pub(crate) fn checksum(self) -> [u8; 2] {
        (!self.folded()).to_be_bytes()
    }
}
