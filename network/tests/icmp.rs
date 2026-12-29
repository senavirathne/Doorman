use std::net::SocketAddr;

use doorman_network::icmp::refusal;
use doorman_network::packet::{Ends, Packet, udp_length, write_udp};

fn sum(bytes: &[u8]) -> u32 {
    let pairs = bytes.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0)));
    let sum: u32 = pairs.sum();
    let sum = (sum >> 16) + (sum & 0xffff);
    (sum >> 16) + (sum & 0xffff)
}

/// A packet of a call, and what the app hears when nobody takes it.
fn refused(app: &str, server: &str, payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let end = |text: &str| text.parse::<SocketAddr>().unwrap();
    let ends = Ends { source: end(app), destination: end(server) };
    let mut packet = vec![0; udp_length(ends, payload.len())];
    write_udp(&mut packet, ends, payload);
    let refusal = refusal(&Packet::read(&mut packet).unwrap());
    (packet, refusal)
}

#[test]
fn an_app_hears_that_nobody_takes_its_packet() {
    let (packet, refusal) = refused("10.255.77.1:50000", "203.0.113.7:3478", b"hello");
    assert_eq!(refusal[20..22], [3, 3], "the port can't be reached");
    assert_eq!((&refusal[12..16], &refusal[16..20]), (&packet[16..20], &packet[12..16]), "it comes from the server");
    assert_eq!(refusal[28..], packet, "it says which packet that was");
    assert_eq!((sum(&refusal[..20]), sum(&refusal[20..])), (0xffff, 0xffff));
    assert_eq!(usize::from(u16::from_be_bytes([refusal[2], refusal[3]])), refusal.len());

    let (packet, refusal) = refused("[fd6f::1]:50000", "[2001:db8::7]:3478", b"hello");
    assert_eq!(refusal[40..42], [1, 4]);
    assert_eq!((&refusal[8..24], &refusal[24..40]), (&packet[24..40], &packet[8..24]));
    assert_eq!(refusal[48..], packet);
    let length = (refusal.len() as u32 - 40).to_be_bytes();
    assert_eq!(sum(&[&refusal[8..40], &length, &[0, 0, 0, 58], &refusal[40..]].concat()), 0xffff);
}

#[test]
fn it_fits_through_every_network() {
    for (app, server) in [("10.255.77.1:50000", "203.0.113.7:3478"), ("[fd6f::1]:50000", "[2001:db8::7]:3478")] {
        let (packet, refusal) = refused(app, server, &[7; 1400]);
        assert!(refusal.len() <= 1280, "{}", refusal.len());
        assert!(refusal.windows(1000).any(|part| part == &packet[..1000]));
    }
}
