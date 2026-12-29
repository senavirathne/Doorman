//! Pings: small packets that ask whether a computer is there, and how far away.

use std::net::IpAddr;

use crate::packet::Sum;

const ICMP: u8 = 1;
const ICMPV6: u8 = 58;
const HEADER: usize = 8;

/// How the kinds of messages are numbered, which differs between IPv4 and IPv6.
struct Kinds {
    ping: u8,
    answer: u8,
    expired: u8,
}

const V4: Kinds = Kinds { ping: 8, answer: 0, expired: 11 };
const V6: Kinds = Kinds { ping: 128, answer: 129, expired: 3 };

pub struct Ping {
    pub source: IpAddr,
    pub destination: IpAddr,
    /// So many routers may pass it on.
    pub lives: u8,
    pub payload: Vec<u8>,
    /// By which the app recognizes the answer.
    number: [u8; 4],
    /// The start of the packet, for a router that reports it.
    start: Vec<u8>,
}

impl Ping {
    /// None if the packet is something else.
    pub fn read(packet: &[u8]) -> Option<Self> {
        let (kinds, source, destination, lives, start, length) = match packet.first()? >> 4 {
            4 => {
                let header = packet.get(..20)?;
                let is_part = u16::from_be_bytes([header[6], header[7]]) & 0x3fff != 0;
                if is_part || header[9] != ICMP {
                    return None;
                }
                let address = |at: usize| IpAddr::from(*header[at..].first_chunk::<4>().expect("the header is longer"));
                let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
                (V4, address(12), address(16), header[8], usize::from(header[0] & 0x0f) * 4, length)
            }
            6 => {
                let header = packet.get(..40)?;
                if header[6] != ICMPV6 {
                    return None;
                }
                let address =
                    |at: usize| IpAddr::from(*header[at..].first_chunk::<16>().expect("the header is longer"));
                let length = 40 + usize::from(u16::from_be_bytes([header[4], header[5]]));
                (V6, address(8), address(24), header[7], 40, length)
            }
            _ => return None,
        };
        let message = packet.get(start..length)?;
        let (header, payload) = message.split_first_chunk::<HEADER>()?;
        let number = [header[4], header[5], header[6], header[7]];
        let start = packet[..start + HEADER].to_vec();
        (header[0] == kinds.ping).then(|| Self { source, destination, lives, payload: payload.to_vec(), number, start })
    }

    pub fn answer(&self) -> Vec<u8> {
        self.packet(self.destination, self.kinds().answer, self.number, &self.payload)
    }

    /// What the router says where the ping has used up its lives.
    pub fn expired(&self, router: IpAddr) -> Vec<u8> {
        self.packet(router, self.kinds().expired, [0; 4], &self.start)
    }

    fn kinds(&self) -> Kinds {
        if self.source.is_ipv4() { V4 } else { V6 }
    }

    /// A message to the app.
    fn packet(&self, from: IpAddr, kind: u8, number: [u8; 4], payload: &[u8]) -> Vec<u8> {
        const LIVES: u8 = 64;
        let mut message = vec![kind, 0, 0, 0];
        message.extend(number);
        message.extend(payload);
        let length = message.len() as u16;
        let mut packet = match (from, self.source) {
            (IpAddr::V4(from), IpAddr::V4(to)) => {
                let mut header = vec![0x45, 0, 0, 0, 0, 0, 0, 0, LIVES, ICMP, 0, 0];
                header[2..4].copy_from_slice(&(20 + length).to_be_bytes());
                header.extend([from.octets(), to.octets()].concat());
                let checksum = Sum::of(&header).checksum();
                header[10..12].copy_from_slice(&checksum);
                let checksum = Sum::of(&message).checksum();
                message[2..4].copy_from_slice(&checksum);
                header
            }
            (from, to) => {
                let mut header = vec![0x60, 0, 0, 0, 0, 0, ICMPV6, LIVES];
                header[4..6].copy_from_slice(&length.to_be_bytes());
                for address in [from, to] {
                    match address {
                        IpAddr::V4(address) => header.extend(address.to_ipv6_mapped().octets()),
                        IpAddr::V6(address) => header.extend(address.octets()),
                    }
                }
                let addresses = Sum::of(&header[8..]).and(Sum(u32::from(length) + u32::from(ICMPV6)));
                let checksum = addresses.and(Sum::of(&message)).checksum();
                message[2..4].copy_from_slice(&checksum);
                header
            }
        };
        packet.extend(message);
        packet
    }
}
