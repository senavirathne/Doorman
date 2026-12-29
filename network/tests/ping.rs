use std::net::IpAddr;

use doorman_network::ping::Ping;

fn checksum_is_right(packet: &[u8]) -> bool {
    let sum = |bytes: &[u8]| -> u32 {
        let pairs = bytes.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0)));
        let sum: u32 = pairs.sum();
        let sum = (sum >> 16) + (sum & 0xffff);
        (sum >> 16) + (sum & 0xffff)
    };
    if packet[0] >> 4 == 4 {
        return sum(&packet[..20]) == 0xffff && sum(&packet[20..]) == 0xffff;
    }
    let length = (packet.len() as u32 - 40).to_be_bytes();
    sum(&[&packet[8..40], &length, &[0, 0, 0, 58], &packet[40..]].concat()) == 0xffff
}

/// A ping from 10.0.0.1 to 1.1.1.1 with number 0x1234, 7 and the text "hello", which three routers may pass on.
fn ping_v4() -> Vec<u8> {
    let mut packet = vec![0x45, 0, 0, 33, 0, 9, 0, 0, 3, 1, 0, 0, 10, 0, 0, 1, 1, 1, 1, 1];
    packet.extend([8, 0, 0, 0, 0x12, 0x34, 0, 7]);
    packet.extend(b"hello");
    packet
}

fn ping_v6() -> Vec<u8> {
    let (source, destination): (std::net::Ipv6Addr, std::net::Ipv6Addr) =
        ("fd00::1".parse().unwrap(), "2001:db8::1".parse().unwrap());
    let mut packet = vec![0x60, 0, 0, 0, 0, 13, 58, 3];
    packet.extend(source.octets());
    packet.extend(destination.octets());
    packet.extend([128, 0, 0, 0, 0x12, 0x34, 0, 7]);
    packet.extend(b"hello");
    packet
}

#[test]
fn a_ping_is_read() {
    for (packet, source, destination) in [(ping_v4(), "10.0.0.1", "1.1.1.1"), (ping_v6(), "fd00::1", "2001:db8::1")] {
        let ping = Ping::read(&packet).unwrap();
        assert_eq!((ping.source, ping.destination), (source.parse().unwrap(), destination.parse::<IpAddr>().unwrap()));
        assert_eq!((ping.lives, &*ping.payload), (3, b"hello".as_slice()));
    }
}

#[test]
fn the_answer_comes_from_where_the_ping_went() {
    for (packet, kind, start) in [(ping_v4(), 0, 20), (ping_v6(), 129, 40)] {
        let ping = Ping::read(&packet).unwrap();
        let answer = ping.answer();
        assert!(checksum_is_right(&answer));
        assert_eq!(answer.len(), packet.len());
        assert_eq!((answer[start], answer[start + 1]), (kind, 0));
        assert_eq!(answer[start + 4..], packet[start + 4..], "the number and the text are the same");
        let half = if start == 20 { 12..16 } else { 8..24 };
        let other_half = if start == 20 { 16..20 } else { 24..40 };
        assert_eq!((&answer[half.clone()], &answer[other_half.clone()]), (&packet[other_half], &packet[half]));
    }
}

/// This is how `tracert` finds the routers on the way.
#[test]
fn a_router_can_say_that_the_ping_got_no_further() {
    for (packet, router, kind, start) in [(ping_v4(), "192.0.2.1", 11, 20), (ping_v6(), "2001:db8:9::1", 3, 40)] {
        let report = Ping::read(&packet).unwrap().expired(router.parse().unwrap());
        assert!(checksum_is_right(&report), "{router}");
        assert_eq!((report[start], report[start + 1]), (kind, 0));
        assert!(report[start + 8..].starts_with(&packet[..start + 8]), "it says which packet that was");
    }
}

#[test]
fn nothing_else_is_a_ping() {
    for packet in [ping_v4(), ping_v6()] {
        for length in 0..packet.len() {
            assert!(Ping::read(&packet[..length]).is_none(), "{length}");
        }
    }
    let changed = |at: usize, value: u8| {
        let mut packet = ping_v4();
        packet[at] = value;
        Ping::read(&packet).is_none()
    };
    assert!(changed(9, 6), "TCP");
    assert!(changed(20, 0), "an answer");
    assert!(changed(6, 0x20), "a part");
}
