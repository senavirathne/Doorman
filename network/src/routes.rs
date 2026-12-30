//! Which way packets go. The most exact route wins, and among those the one with the lowest metric.

use std::cmp::Reverse;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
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
    /// Whether Windows doesn't use it at the moment. Its own VPN has Windows ignore the other ways to the internet, so that
    /// nothing goes past the VPN.
    pub is_ignored: bool,
    /// Whether Windows ignores that a program has chosen its adapter, and only looks at the routes. That is so while the
    /// adapter passes on what other devices send, such as at a mobile hotspot.
    pub is_weak: bool,
    /// The next station, such as the router at home. None if the adapter itself leads there, as for some VPNs.
    pub router: Option<IpAddr>,
}

/// Over the router of a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub interface: u32,
    pub router: IpAddr,
}

impl Route {
    fn way(&self) -> Option<Way> {
        Some(Way { interface: self.interface, router: self.router? })
    }
}

/// None if no route leads there.
pub fn way_to(routes: &[Route], address: IpAddr) -> Option<u32> {
    best(routes.iter().filter(|route| !route.is_ignored), address).map(|route| route.interface)
}

/// The way that the packets of a VPN have to take to its server. They can't go through the VPN itself, but only over a
/// router. That is a device around this PC. Some tunnels also name one, but it isn't. A way only to this server doesn't
/// count, because it can be one from the network before. One that Windows ignores for apps does.
pub fn way_outside(routes: &[Route], server: IpAddr) -> Option<Way> {
    let is_around = |way: Way| {
        let mut own = routes.iter().filter(|route| route.is_own_network && route.interface == way.interface);
        own.any(|network| network.prefix != Prefix::only(way.router) && network.prefix.contains(way.router))
    };
    let leads_outside = |route: &&Route| route.prefix != Prefix::only(server) && route.way().is_some_and(is_around);
    best(routes.iter().filter(leads_outside), server)?.way()
}

/// The way only to this server, if somebody has made one.
pub fn way_only_to(routes: &[Route], server: IpAddr) -> Option<Way> {
    routes.iter().find(|route| route.prefix == Prefix::only(server))?.way()
}

fn best<'a>(routes: impl Iterator<Item = &'a Route>, address: IpAddr) -> Option<&'a Route> {
    let leading = routes.filter(|route| route.prefix.contains(address));
    leading.min_by_key(|route| (Reverse(route.prefix.length), route.metric))
}

/// All addresses that a single device can have. The rest is for many at once.
pub fn single_devices() -> Vec<Prefix> {
    const V4: [&str; 3] = ["0.0.0.0/1", "128.0.0.0/2", "192.0.0.0/3"];
    const V6: [&str; 8] = ["::/1", "8000::/2", "c000::/3", "e000::/4", "f000::/5", "f800::/6", "fc00::/7", "fe00::/8"];
    V4.iter().chain(&V6).map(|text| text.parse().expect("these are prefixes")).collect()
}

/// The routers that lead to the internet over IPv4. The one in use comes first.
pub fn ways_out(routes: &[Route]) -> Vec<Way> {
    let is_way_out = |route: &&Route| route.prefix.length == 0 && route.prefix.address.is_ipv4() && !route.is_ignored;
    let mut routes: Vec<&Route> = routes.iter().filter(is_way_out).collect();
    routes.sort_by_key(|route| route.metric);
    routes.into_iter().filter_map(Route::way).collect()
}

/// The addresses that have a route of their own over a router. Programs make such a route to the server of a VPN, so that
/// its packets don't go into the VPN again.
pub fn on_their_own(routes: &[Route]) -> Vec<IpAddr> {
    let is_on_its_own = |route: &&Route| {
        route.prefix == Prefix::only(route.prefix.address) && route.router.is_some() && !route.is_own_network
    };
    routes.iter().filter(is_on_its_own).map(|route| route.prefix.address).collect()
}

/// The routes that an adapter with the lowest metric needs to get all that would go to the others: the two halves of each.
pub fn to_cover(routes: &[Route]) -> Vec<Prefix> {
    let mut covered = Vec::new();
    let on_their_own: Vec<Prefix> = on_their_own(routes).into_iter().map(Prefix::only).collect();
    let away = routes.iter().filter(|route| !route.is_own_network && !route.is_ignored).map(|route| route.prefix);
    let mut routes: Vec<Prefix> = away.filter(|prefix| prefix.leads_away() && !on_their_own.contains(prefix)).collect();
    routes.sort_by_key(|prefix| prefix.address.is_ipv6());
    for half in routes.iter().flat_map(Prefix::more_exact) {
        if !covered.contains(&half) {
            covered.push(half);
        }
    }
    covered
}

/// The routes that an adapter needs so that connections with its own address still find a way over it, for IPv4 and IPv6.
/// With the highest metric, nothing else goes there.
pub fn last_resort(stay: [bool; 2]) -> Vec<Prefix> {
    let everything = [[0; 4].into(), [0; 16].into()].map(|address| Prefix { address, length: 0 });
    everything.into_iter().zip(stay).filter_map(|(prefix, stays)| stays.then_some(prefix)).collect()
}

/// The adapters over which what Doorman covers would leave without it, for IPv4 and IPv6.
pub fn exits(routes: &[Route], covered: &[Prefix]) -> [Vec<u32>; 2] {
    [true, false].map(|is_ipv4| {
        let mut exits = Vec::new();
        for prefix in covered.iter().filter(|prefix| prefix.address.is_ipv4() == is_ipv4) {
            if let Some(exit) = way_to(routes, prefix.address).filter(|exit| !exits.contains(exit)) {
                exits.push(exit);
            }
        }
        exits
    })
}

/// Whether Doorman's own connections would come back to it. It chooses an adapter for each of them. If Windows ignores that,
/// only the routes count, and they lead to Doorman.
pub fn lead_back(routes: &[Route], covered: &[Prefix]) -> bool {
    let way_to = |prefix: &Prefix| best(routes.iter().filter(|route| !route.is_ignored), prefix.address);
    covered.iter().filter_map(way_to).any(|route| route.is_weak)
}

/// Where the devices around this PC are, such as printers and the router. The networks for all of them at once come first.
pub fn own_networks(routes: &[Route]) -> Vec<Prefix> {
    let always = ["224.0.0.0/4", "255.255.255.255/32", "ff00::/8", "169.254.0.0/16", "fe80::/10"];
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

    /// A single address.
    pub fn only(address: IpAddr) -> Self {
        Self { address, length: if address.is_ipv4() { 32 } else { 128 } }
    }

    /// The network of an adapter that has only one neighbor, given one of the two.
    pub fn of_two(address: IpAddr) -> Self {
        let length = if address.is_ipv4() { 30 } else { 126 };
        let start = match address {
            IpAddr::V4(address) => IpAddr::V4((u32::from(address) & !3).into()),
            IpAddr::V6(address) => IpAddr::V6((u128::from(address) & !3).into()),
        };
        Self { address: start, length }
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

    /// Whether it is for many devices at once.
    pub fn is_for_all(&self) -> bool {
        self.address.is_multicast() || self.address == IpAddr::V4(Ipv4Addr::BROADCAST)
    }

    /// What both have in common. None if that is nothing.
    pub fn and(self, other: Self) -> Option<Self> {
        let (short, long) = if self.length < other.length { (self, other) } else { (other, self) };
        short.contains(long.address).then_some(long)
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
