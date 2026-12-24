use doorman::{Flow, flows};

const TCP: u8 = 6;
const UDP: u8 = 17;
const WAYS_OUT: [Option<&str>; 2] = [Some("en0"), Some("en0")];

/// Builds a state as xnu's pf_state_export does.
fn state(id: u64, interface: &str, protocol: u8, [local, remote]: [&str; 2], bytes: [u64; 2]) -> Vec<u8> {
    let mut state = vec![0; 297];
    state[..8].copy_from_slice(&id.to_ne_bytes());
    state[8..8 + interface.len()].copy_from_slice(interface.as_bytes());
    // Each end is there twice, in case of a translation of addresses.
    for (offset, end) in [(24, local), (48, local), (72, remote), (96, remote)] {
        match end.parse().unwrap() {
            std::net::SocketAddr::V4(end) => {
                state[offset..offset + 4].copy_from_slice(&end.ip().octets());
                (state[282], state[283]) = (2, 2);
            }
            std::net::SocketAddr::V6(end) => {
                state[offset..offset + 16].copy_from_slice(&end.ip().octets());
                (state[282], state[283]) = (30, 30);
            }
        }
        let port = end.rsplit(':').next().unwrap().parse::<u16>().unwrap();
        state[offset + 16..offset + 18].copy_from_slice(&port.to_be_bytes());
    }
    for (offset, bytes) in [(260, bytes[0]), (268, bytes[1])] {
        state[offset..offset + 4].copy_from_slice(&((bytes >> 32) as u32).to_ne_bytes());
        state[offset + 4..offset + 8].copy_from_slice(&(bytes as u32).to_ne_bytes());
    }
    (state[284], state[285]) = (protocol, 2);
    state
}

fn flow(id: u64, [local, remote]: [&str; 2], bytes: u64, counts: bool) -> Flow {
    Flow { id, local: local.parse().unwrap(), remote: remote.parse().unwrap(), bytes, counts }
}

/// The largest is more than fits in 32 bits.
#[test]
fn reads_the_ends_and_the_bytes_of_both_directions() {
    const V4: [&str; 2] = ["192.168.1.5:50000", "203.0.113.7:3478"];
    const V6: [&str; 2] = ["[2001:db8::5]:50001", "[2001:db8:7::7]:3479"];
    let table = [
        state(1, "en0", UDP, V4, [102_800, 5_000_000_000]),
        state(2, "en0", TCP, V4, [1, 1]),
        state(3, "en0", UDP, V6, [7, 0]),
    ];
    assert_eq!(flows(&table.concat(), WAYS_OUT), [flow(1, V4, 5_000_102_800, true), flow(3, V6, 7, true)]);
}

/// A VPN sends everything a second time, through its tunnel.
#[test]
fn only_what_apps_send_to_the_internet_counts() {
    let counts =
        |interface: &str, ends: [&str; 2], ways_out| flows(&state(1, interface, UDP, ends, [1, 1]), ways_out)[0].counts;
    let to = |remote| ["192.168.1.5:50000", remote];
    assert!(counts("en0", to("203.0.113.7:3478"), WAYS_OUT));
    for own_network in ["192.168.1.1:53", "10.1.2.3:5000", "169.254.1.2:5000", "224.0.0.251:5353", "255.255.255.255:67"]
    {
        assert!(!counts("en0", to(own_network), WAYS_OUT), "{own_network}");
    }
    for own_network in ["[fe80::7]:5000", "[fd00::7]:5000", "[ff02::fb]:5353"] {
        assert!(!counts("en0", ["[2001:db8::5]:50001", own_network], WAYS_OUT), "{own_network}");
    }

    let through_tunnel = [Some("utun4"), Some("en0")]; // this one is only for IPv4
    assert!(counts("utun4", ["10.8.0.2:50000", "203.0.113.7:3478"], through_tunnel), "a call");
    assert!(!counts("en0", to("198.51.100.9:51820"), through_tunnel), "the tunnel");
    assert!(counts("en0", ["[2001:db8::5]:50001", "[2001:db8:7::7]:3479"], through_tunnel), "past the tunnel");
    assert!(!counts("en0", to("203.0.113.7:3478"), [None, None]), "no way out");
    assert!(!counts("all", to("203.0.113.7:443"), WAYS_OUT), "Doorman refuses QUIC");
}

#[test]
fn leaves_out_a_part_of_a_state() {
    assert_eq!(flows(&[], WAYS_OUT), []);
    let table = state(1, "en0", UDP, ["192.168.1.5:50000", "203.0.113.7:3478"], [1, 1]);
    assert_eq!(flows(&table[..296], WAYS_OUT), []);
    assert_eq!(flows(&[&table[..], &table[..100]].concat(), WAYS_OUT).len(), 1);
}
