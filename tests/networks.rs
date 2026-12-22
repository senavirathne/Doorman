//! Networks, which Doorman recognizes by their router.

use doorman::{Network, Router, routers};

const FRITZ: &str = "a4:91:b1:00:11:22";

#[test]
fn a_router_has_a_hardware_address() {
    let router: Router = FRITZ.parse().unwrap();
    assert_eq!("A4:91:b1:0:11:22".parse(), Ok(router), "arp leaves out zeros");
    assert_eq!(router.to_string(), FRITZ);
    for wrong in
        ["", "a4:91:b1:00:11", "a4:91:b1:00:11:22:33", "a4:91:b1:00:11:2g", "a4:91:b1:00:11:222", "192.168.1.1"]
    {
        assert!(wrong.parse::<Router>().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_network_is_a_router_and_a_name() {
    let network: Network = "a4:91:b1:0:11:22 Hotel Zur Post".parse().unwrap();
    assert_eq!((network.router.to_string().as_str(), network.name.as_str()), (FRITZ, "Hotel Zur Post"));
    assert_eq!(network.to_string(), format!("{FRITZ} Hotel Zur Post"));
    for wrong in [FRITZ, "a4:91:b1:0:11:22 ", "Home", "a4:91:b1:0:11:22 two\u{7}"] {
        assert!(wrong.parse::<Network>().is_err(), "{wrong:?}");
    }
}

/// The kernel's messages, as `struct rt_msghdr` and what follows it in xnu's `rt_msg2`.
struct Table(Vec<u8>);

impl Table {
    const DESTINATION: u32 = 0x1;
    const GATEWAY: u32 = 0x2;
    const NETMASK: u32 = 0x4;

    fn add(&mut self, addresses: u32, parts: &[Vec<u8>]) {
        let mut body = Vec::new();
        for part in parts {
            body.extend(part);
            let padded = part.len().next_multiple_of(4).max(4); // an empty address takes four bytes, too
            body.resize(body.len() + padded - part.len(), 0xff);
        }
        let mut header = vec![0; 92];
        header[..2].copy_from_slice(&((92 + body.len()) as u16).to_ne_bytes());
        header[12..16].copy_from_slice(&addresses.to_ne_bytes());
        self.0.extend(header);
        self.0.extend(body);
    }

    /// A route to a network behind a router.
    fn route(mut self, destination: [u8; 4], netmask: Vec<u8>, router: [u8; 4]) -> Self {
        let parts = [address(destination), address(router), netmask];
        self.add(Self::DESTINATION | Self::GATEWAY | Self::NETMASK, &parts);
        self
    }

    /// Another device in the same network. Its hardware address can be unknown yet.
    fn neighbor(mut self, address_of: [u8; 4], hardware: &[u8]) -> Self {
        let mut link = vec![20, 18, 11, 0, 6, 3, hardware.len() as u8, 0];
        link.extend(b"en0");
        link.extend(hardware);
        link.resize(20, 0);
        self.add(Self::DESTINATION | Self::GATEWAY, &[address(address_of), link]);
        self
    }
}

fn address(address: [u8; 4]) -> Vec<u8> {
    let mut bytes = vec![16, 2, 0, 0];
    bytes.extend(address);
    bytes.resize(16, 0);
    bytes
}

const ANYWHERE: [u8; 4] = [0; 4];
const HARDWARE: [u8; 6] = [0xa4, 0x91, 0xb1, 0, 0x11, 0x22];

#[test]
fn finds_the_router_that_leads_to_the_internet() {
    let table = Table(Vec::new())
        .route(ANYWHERE, vec![], [192, 168, 1, 1])
        .route([10, 0, 0, 0], vec![5, 0, 0, 0, 0xff], [192, 168, 1, 7])
        .neighbor([192, 168, 1, 1], &HARDWARE)
        .neighbor([192, 168, 1, 7], &[2, 2, 2, 2, 2, 2]);
    assert_eq!(routers(&table.0), [FRITZ.parse().unwrap()]);
}

/// Such as a network that this Mac has just joined, or a VPN.
#[test]
fn a_router_can_have_no_hardware_address() {
    let table = Table(Vec::new()).route(ANYWHERE, vec![], [192, 168, 1, 1]).neighbor([192, 168, 1, 1], &[]);
    assert_eq!(routers(&table.0), []);
    let vpn = Table(Vec::new())
        .route(ANYWHERE, vec![5, 0, 0, 0, 0x80], [10, 8, 0, 1])
        .route(ANYWHERE, vec![], [192, 168, 1, 1])
        .neighbor([192, 168, 1, 1], &HARDWARE);
    assert_eq!(routers(&vpn.0), [FRITZ.parse().unwrap()], "the network below it still counts");
}

#[test]
fn a_broken_table_does_no_harm() {
    let table = Table(Vec::new()).route(ANYWHERE, vec![], [192, 168, 1, 1]).neighbor([192, 168, 1, 1], &HARDWARE).0;
    for length in 0..table.len() {
        assert_eq!(routers(&table[..length]), []);
    }
    for position in 0..table.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut broken = table.clone();
            broken[position] = value;
            routers(&broken); // may find nothing, but must return
        }
    }
}
