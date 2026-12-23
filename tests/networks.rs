//! Networks, which Doorman recognizes by their router.

use doorman::{Network, Router, WayOut, routers, way_out};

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
            let part = if part.is_empty() { &[0; 4] } else { &part[..] }; // the first byte is the length
            body.extend(part);
            body.resize(body.len().next_multiple_of(4), 0xff);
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
        self.add(Self::DESTINATION | Self::GATEWAY, &[address(address_of), link(hardware)]);
        self
    }
}

fn link(hardware: &[u8]) -> Vec<u8> {
    let mut link = vec![20, 18, 11, 0, 6, 3, hardware.len() as u8, 0];
    link.extend(b"en0");
    link.extend(hardware);
    link.resize(20, 0);
    link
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

/// A dongle and Wi-Fi can both have a router at 192.168.8.1, so the interface counts too.
#[test]
fn a_network_has_its_own_way_out() {
    let mut table = Table(Vec::new())
        .route(ANYWHERE, vec![], [192, 168, 8, 1])
        .route(ANYWHERE, vec![], [192, 168, 1, 1])
        .neighbor([192, 168, 8, 1], &HARDWARE)
        .0;
    table[4..6].copy_from_slice(&5_u16.to_ne_bytes());
    assert_eq!(way_out(&table), Some(WayOut { interface: 5, router: [192, 168, 8, 1].into() }), "the first is in use");
    let without_internet = Table(Vec::new()).neighbor([192, 168, 1, 1], &HARDWARE);
    assert_eq!(way_out(&without_internet.0), None);
}

#[test]
fn a_vpn_keeps_the_way_out_of_the_network_below_it() {
    let mut table = Table(Vec::new()).route(ANYWHERE, vec![5, 0, 0, 0, 0x80], [10, 8, 0, 1]);
    table.add(Table::DESTINATION | Table::GATEWAY | Table::NETMASK, &[address(ANYWHERE), link(&[]), vec![]]);
    let table = table.route(ANYWHERE, vec![], [192, 168, 1, 1]);
    assert_eq!(way_out(&table.0).map(|way| way.router), Some([192, 168, 1, 1].into()));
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
        way_out(&table[..length]);
    }
    for position in 0..table.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut broken = table.clone();
            broken[position] = value;
            routers(&broken); // may find nothing, but must return
            way_out(&broken);
        }
    }
}
