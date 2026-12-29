use std::net::SocketAddr;

use doorman_network::packet::{self, Ends, Packet, Protocol};

/// The first packet of a connection, from an app at 10.0.0.1 to a server.
const TO_SERVER: &str =
    "45000034abcd4000800608f00a000001cb007105c35001bb0000000100000000800200ff62fe0000020405b40103030801010402";

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

fn ends(source: &str, destination: &str) -> Ends {
    Ends { source: source.parse().unwrap(), destination: destination.parse().unwrap() }
}

/// Sums up all of it again, the way that the receiver does.
fn has_right_checksums(packet: &[u8]) -> bool {
    let sum = |parts: &[&[u8]]| {
        let bytes = parts.concat();
        let sum: u32 =
            bytes.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0))).sum();
        let sum = (sum >> 16) + (sum & 0xffff);
        (sum >> 16) + (sum & 0xffff)
    };
    let (addresses, protocol, start) = match packet[0] >> 4 {
        4 => (&packet[12..20], packet[9], usize::from(packet[0] & 15) * 4),
        _ => (&packet[8..40], packet[6], 40),
    };
    let rest = &packet[start..];
    let length = u16::try_from(rest.len()).unwrap().to_be_bytes();
    let is_header_right = packet[0] >> 4 == 6 || sum(&[&packet[..start]]) == 0xffff;
    is_header_right && sum(&[addresses, &[0, protocol], &length, rest]) == 0xffff
}

/// A packet of TCP with this payload and these flags.
fn tcp(ends: Ends, flags: u8, payload: &[u8]) -> Vec<u8> {
    let header = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0x50, flags, 1, 0, 0, 0, 0, 0];
    let data = [&header, payload].concat();
    let mut packet = vec![0; packet::udp_length(ends, data.len() - 8)];
    packet::write_udp(&mut packet, ends, &data[8..]);
    let start = packet.len() - data.len();
    packet[start + 4..start + 8].copy_from_slice(&[0, 0, 0, 1]); // where UDP has its length and checksum
    packet[if start == 20 { 9 } else { 6 }] = 6;
    if start == 20 {
        packet[10..12].fill(0);
        let sum: u32 = packet[..20].chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(pair[1])).sum();
        let sum = !((sum >> 16) + (sum & 0xffff)) as u16;
        packet[10..12].copy_from_slice(&sum.to_be_bytes());
    }
    let addresses = if start == 20 { packet[12..20].to_vec() } else { packet[8..40].to_vec() };
    let whole = [&addresses[..], &[0, 6], &(data.len() as u16).to_be_bytes(), &packet[start..]].concat();
    let sum: u32 = whole.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0))).sum();
    let sum = (sum >> 16) + (sum & 0xffff);
    let checksum = !((sum >> 16) + (sum & 0xffff)) as u16;
    packet[start + 16..start + 18].copy_from_slice(&checksum.to_be_bytes());
    packet
}

#[test]
fn a_packet_says_where_it_comes_from_and_goes_to() {
    let mut bytes = bytes(TO_SERVER);
    assert!(has_right_checksums(&bytes));
    let packet = Packet::read(&mut bytes).unwrap();
    assert_eq!(packet.protocol(), Protocol::Tcp);
    assert_eq!(packet.ends(), ends("10.0.0.1:50000", "203.0.113.5:443"));
    assert!(packet.is_first());
}

#[test]
fn only_the_first_packet_of_a_connection_is_the_first() {
    let ends = ends("10.0.0.1:50000", "203.0.113.5:443");
    for (flags, is_first) in [(0x02, true), (0x12, false), (0x10, false), (0x18, false), (0x04, false)] {
        assert_eq!(Packet::read(&mut tcp(ends, flags, b"")).unwrap().is_first(), is_first, "{flags:#x}");
    }
}

#[test]
fn a_packet_can_get_other_ends() {
    let v4 = (ends("10.0.0.1:50000", "203.0.113.5:443"), ends("10.0.0.2:7", "10.0.0.1:60000"));
    let v6 = (ends("[fd00::1]:50000", "[2001:db8::5]:443"), ends("[fd00::2]:7", "[fd00::1]:60000"));
    for (before, after) in [v4, v6] {
        for payload in [b"".as_slice(), b"odd", b"even", &[0xff; 1401]] {
            let mut bytes = tcp(before, 0x18, payload);
            let original = bytes.clone();
            assert!(has_right_checksums(&bytes), "the test itself");
            Packet::read(&mut bytes).unwrap().readdress(after);
            assert_eq!(Packet::read(&mut bytes).unwrap().ends(), after);
            assert!(has_right_checksums(&bytes), "{after:?}, {} bytes", payload.len());
            Packet::read(&mut bytes).unwrap().readdress(before);
            assert_eq!(bytes, original);
        }
    }
}

#[test]
fn a_packet_of_udp_is_written_and_read() {
    for ends in [ends("203.0.113.5:53", "10.0.0.1:50000"), ends("[2001:db8::5]:53", "[fd00::1]:50000")] {
        for payload in [b"".as_slice(), b"odd", b"even", &[0xff; 1401]] {
            let mut bytes = vec![0xaa; packet::udp_length(ends, payload.len())]; // memory that has been in use
            packet::write_udp(&mut bytes, ends, payload);
            assert!(has_right_checksums(&bytes), "{ends:?}, {} bytes", payload.len());
            let packet = Packet::read(&mut bytes).unwrap();
            assert_eq!((packet.protocol(), packet.ends()), (Protocol::Udp, ends));
            assert_eq!(packet.payload(), payload);
        }
    }
}

/// In IPv4, a checksum of 0 says that there is none.
#[test]
fn udp_without_a_checksum_stays_without() {
    let before = ends("203.0.113.5:53", "10.0.0.1:50000");
    let mut bytes = vec![0; packet::udp_length(before, 4)];
    packet::write_udp(&mut bytes, before, b"even");
    bytes[26..28].fill(0);
    Packet::read(&mut bytes).unwrap().readdress(ends("203.0.113.9:53", "10.0.0.7:4"));
    assert_eq!(bytes[26..28], [0, 0]);
}

/// The checksum itself can turn out to be 0. Then it is written as 0xffff, which means the same.
#[test]
fn a_checksum_of_udp_never_says_that_there_is_none() {
    let to = "10.0.0.1:50000".parse::<SocketAddr>().unwrap();
    let from = |port: u16| format!("203.0.113.5:{port}").parse().unwrap();
    for port in 1..=u16::MAX {
        let ends = Ends { source: from(port), destination: to };
        let mut bytes = vec![0; packet::udp_length(ends, 0)];
        packet::write_udp(&mut bytes, ends, b"");
        assert_ne!(bytes[26..28], [0, 0], "{port}");
        Packet::read(&mut bytes).unwrap().readdress(Ends { source: from(port ^ 0x5555 | 1), destination: to });
        assert_ne!(bytes[26..28], [0, 0], "{port}");
    }
}

#[test]
fn the_payload_begins_after_the_options() {
    let mut bytes = bytes(TO_SERVER);
    assert_eq!(Packet::read(&mut bytes).unwrap().payload(), b"");
    let mut with_data = tcp(ends("10.0.0.1:1", "10.0.0.2:2"), 0x18, b"hello");
    assert_eq!(Packet::read(&mut with_data).unwrap().payload(), b"hello");
}

/// The adapter can hand over more bytes than the packet has.
#[test]
fn a_packet_ends_where_it_says() {
    let mut bytes = tcp(ends("10.0.0.1:1", "10.0.0.2:2"), 0x18, b"hello");
    bytes.extend(b"more");
    assert_eq!(Packet::read(&mut bytes).unwrap().payload(), b"hello");
}

#[test]
fn what_is_no_whole_packet_of_tcp_or_udp_is_left_alone() {
    let whole = bytes(TO_SERVER);
    for length in 0..whole.len() {
        assert!(Packet::read(&mut whole[..length].to_vec()).is_none(), "{length} bytes");
    }
    let change = |at: usize, value: u8| {
        let mut changed = whole.clone();
        changed[at] = value;
        Packet::read(&mut changed).is_none()
    };
    assert!(change(6, 0x20), "more parts follow");
    assert!(change(7, 0x01), "it isn't the first part");
    assert!(change(9, 1), "ICMP");
    assert!(change(0, 0x41), "a header that is too short");
    assert!(change(0, 0x15), "an unknown version");
    assert!(change(32, 0x10), "a header of TCP that is too short");
    assert!(change(32, 0xf0), "a header of TCP that is too long");
}
