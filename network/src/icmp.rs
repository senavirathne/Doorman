//! What computers tell each other about packets.

use std::net::IpAddr;

use crate::packet::{Packet, Sum};

pub(crate) const ICMP: u8 = 1;
pub(crate) const ICMPV6: u8 = 58;
pub(crate) const HEADER: usize = 8;

/// Tells an app that nobody takes its packet, as if it came from there. So the app doesn't wait for an answer.
pub fn refusal(packet: &Packet) -> Vec<u8> {
    /// So much of the packet at most, because a message has to fit through every network.
    const MOST: usize = 1200;
    let (ends, bytes) = (packet.ends(), packet.bytes());
    let kind = if ends.source.is_ipv4() { [3, 3] } else { [1, 4] }; // this port can't be reached
    message(ends.destination.ip(), ends.source.ip(), kind, [0; 4], &bytes[..bytes.len().min(MOST)])
}

/// The kind has two numbers, which differ between IPv4 and IPv6.
pub(crate) fn message(from: IpAddr, to: IpAddr, kind: [u8; 2], number: [u8; 4], payload: &[u8]) -> Vec<u8> {
    const LIVES: u8 = 64;
    let mut message = [&kind[..], &[0, 0], &number, payload].concat();
    let length = message.len() as u16;
    let mut packet = match (from, to) {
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
