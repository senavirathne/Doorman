//! Which way packets go. The most exact route wins, and among those the one with the lowest metric.

use std::cmp::Reverse;
use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

/// All addresses that begin with the same bits, such as 198.18.0.0/15.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Prefix {
    address: IpAddr,
    length: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Route {
    pub prefix: Prefix,
    pub interface: u32,
    /// Of the route and its interface together.
    pub metric: u32,
    /// Whether it only leads to the devices around, such as at home. Windows makes these routes itself.
    pub is_own_network: bool,
}

/// None if no route leads there.
pub fn way_to(routes: &[Route], address: IpAddr) -> Option<u32> {
    let leading = routes.iter().filter(|route| route.prefix.contains(address));
    leading.min_by_key(|route| (Reverse(route.prefix.length), route.metric)).map(|route| route.interface)
}

/// The routes that an adapter with the lowest metric needs to get all that would go to the others: the two halves of each.
pub fn to_cover(routes: &[Route]) -> Vec<Prefix> {
    let mut covered = Vec::new();
    let away = routes.iter().filter(|route| !route.is_own_network).map(|route| route.prefix);
    let mut routes: Vec<Prefix> = away.filter(Prefix::leads_away).collect();
    routes.sort_by_key(|prefix| prefix.address.is_ipv6());
    for half in routes.iter().flat_map(Prefix::more_exact) {
        if !covered.contains(&half) {
            covered.push(half);
        }
    }
    covered
}

/// Where the devices around this PC are, such as printers and the router.
pub fn own_networks(routes: &[Route]) -> Vec<Prefix> {
    let always = ["224.0.0.0/4", "255.255.255.255/32", "169.254.0.0/16", "ff00::/8", "fe80::/10"];
    let mut networks: Vec<Prefix> = always.iter().map(|text| text.parse().expect("these are prefixes")).collect();
    for network in routes.iter().filter(|route| route.is_own_network).map(|route| route.prefix) {
        let has_others = 0 < network.length && network.length < network.bits() - 1;
        if has_others && !network.address.is_loopback() && !networks.contains(&network) {
            networks.push(network);
        }
    }
    networks
}

impl Prefix {
    /// None if the address has fewer bits than that, or bits after the prefix.
    pub fn new(address: IpAddr, length: u8) -> Option<Self> {
        let prefix = Self { address, length };
        (length <= prefix.bits() && number(address) & !prefix.mask() == 0).then_some(prefix)
    }

    pub fn address(&self) -> IpAddr {
        self.address
    }

    pub fn length(&self) -> u8 {
        self.length
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        let differences = number(self.address) ^ number(address);
        self.address.is_ipv4() == address.is_ipv4() && differences & self.mask() == 0
    }

    /// Its halves. A single address has none, and stays as it is.
    fn more_exact(&self) -> Vec<Self> {
        if self.length == self.bits() {
            return vec![*self];
        }
        let length = self.length + 1;
        let upper = number(self.address) | 1 << (128 - u32::from(length));
        let address = match self.address {
            IpAddr::V4(_) => IpAddr::V4(((upper >> 96) as u32).into()),
            IpAddr::V6(_) => IpAddr::V6(upper.into()),
        };
        vec![Self { address: self.address, length }, Self { address, length }]
    }

    /// Not for addresses that stay on this PC or on one cable.
    fn leads_away(&self) -> bool {
        let is_on_the_spot = match self.address {
            IpAddr::V4(address) => address.is_loopback() || address.is_link_local() || address.is_broadcast(),
            IpAddr::V6(address) => address.is_loopback() || address.is_unicast_link_local(),
        };
        !self.address.is_multicast() && !is_on_the_spot
    }

    fn bits(&self) -> u8 {
        if self.address.is_ipv4() { 32 } else { 128 }
    }

    fn mask(&self) -> u128 {
        u128::MAX.checked_shl(128 - u32::from(self.length)).unwrap_or(0)
    }
}

/// The bits of the address, all the way to the left.
fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => u128::from(u32::from(address)) << 96,
        IpAddr::V6(address) => address.into(),
    }
}

impl FromStr for Prefix {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let prefix =
            text.split_once('/').and_then(|(address, length)| Self::new(address.parse().ok()?, length.parse().ok()?));
        prefix.ok_or_else(|| format!("“{text}” is no prefix, such as 198.18.0.0/15"))
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}/{}", self.address, self.length)
    }
}
