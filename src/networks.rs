//! Networks, which Doorman recognizes by their router. macOS tells the name of a Wi-Fi network only to apps
//! that may know where the Mac is.
//!
//! The router's hardware address is in the kernel's routing table, `sysctl net.route`. That is a series of
//! messages: `struct rt_msghdr` from xnu and then addresses, each padded to 4 bytes.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::path::Path;
use std::str::FromStr;

use crate::{Invalid, activity};

const HEADER_LENGTH: usize = 92;
const DESTINATION: u32 = 0x1;
const GATEWAY: u32 = 0x2;
const NETMASK: u32 = 0x4;
const INTERNET: u8 = 2;
const LINK: u8 = 18;

/// A network with the name that someone gave it, such as `a4:91:b1:00:11:22 Home`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub router: Router,
    pub name: String,
}

/// A router's hardware address, such as `a4:91:b1:00:11:22`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Router([u8; 6]);

/// How this Mac reaches the internet. Another network has another way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WayOut {
    /// The number of the interface, such as the one that a dongle brings along.
    pub interface: u16,
    pub router: Ipv4Addr,
}

impl From<[u8; 6]> for Router {
    fn from(address: [u8; 6]) -> Self {
        Self(address)
    }
}

impl Router {
    /// Asks a running firewall for the routers that connect this Mac to the internet. The one in use comes first.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Vec<Self>> {
        let routers = activity::ask(socket.as_ref(), "routers")?;
        Ok(routers.lines().filter_map(|line| line.parse().ok()).collect())
    }
}

/// The routers in the kernel's table that lead to the internet.
pub fn routers(table: &[u8]) -> Vec<Router> {
    let mut ways_out = Vec::new();
    let mut neighbors = HashMap::new();
    for Route { destination, is_default, gateway, .. } in messages(table).filter_map(route) {
        match gateway {
            Gateway::Address(address) if is_default => ways_out.push(address),
            Gateway::Address(_) => {}
            Gateway::Hardware(router) => drop(neighbors.insert(destination, router)),
        }
    }
    ways_out.iter().filter_map(|address| neighbors.get(address).copied()).collect()
}

/// The way that is in use. None without a network.
pub fn way_out(table: &[u8]) -> Option<WayOut> {
    messages(table).filter_map(route).find_map(|route| match route.gateway {
        Gateway::Address(router) if route.is_default => Some(WayOut { interface: route.interface, router }),
        _ => None,
    })
}

struct Route {
    interface: u16,
    destination: Ipv4Addr,
    /// Whether it leads to every address without a route of its own.
    is_default: bool,
    gateway: Gateway,
}

enum Gateway {
    Address(Ipv4Addr),
    /// The destination is a neighbor.
    Hardware(Router),
}

fn messages(table: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = table;
    std::iter::from_fn(move || {
        let length = usize::from(u16::from_ne_bytes(*rest.first_chunk()?));
        let message = rest.get(..length).filter(|message| message.len() >= HEADER_LENGTH)?;
        rest = &rest[length..];
        Some(message)
    })
}

fn route(message: &[u8]) -> Option<Route> {
    let interface = u16::from_ne_bytes(*message.get(4..)?.first_chunk()?);
    let present = u32::from_ne_bytes(*message.get(12..)?.first_chunk()?);
    if present & (DESTINATION | GATEWAY) != DESTINATION | GATEWAY {
        return None;
    }
    let addresses = &message[HEADER_LENGTH..];
    let destination = first_address(addresses)?;
    let addresses = addresses.get(destination.len().next_multiple_of(4)..)?;
    let gateway = first_address(addresses)?;
    let netmask_length = addresses.get(gateway.len().next_multiple_of(4)..).and_then(<[u8]>::first);
    let destination = internet_address(destination)?;
    let is_default = destination.is_unspecified() && (present & NETMASK == 0 || netmask_length == Some(&0));
    let gateway = match *gateway.get(1)? {
        INTERNET => Gateway::Address(internet_address(gateway)?),
        LINK => Gateway::Hardware(hardware_address(gateway)?),
        _ => return None,
    };
    Some(Route { interface, destination, is_default, gateway })
}

/// The first byte is the length.
fn first_address(addresses: &[u8]) -> Option<&[u8]> {
    addresses.get(..usize::from(*addresses.first()?))
}

/// From `struct sockaddr_in`.
fn internet_address(address: &[u8]) -> Option<Ipv4Addr> {
    let is_internet = address.get(1) == Some(&INTERNET);
    is_internet.then(|| address.get(4..)?.first_chunk::<4>().map(|bytes| Ipv4Addr::from(*bytes)))?
}

/// From `struct sockaddr_dl`: the interface's name, and then the address.
fn hardware_address(address: &[u8]) -> Option<Router> {
    let (name_length, length) = (usize::from(*address.get(5)?), *address.get(6)?);
    let bytes = address.get(8 + name_length..)?.first_chunk()?;
    (length == 6).then_some(Router(*bytes))
}

impl FromStr for Network {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (router, name) = text.trim().split_once(' ').ok_or(Invalid)?;
        Ok(Self { router: router.parse()?, name: network_name(name).ok_or(Invalid)?.to_string() })
    }
}

/// None if it can't be the name of a network, which ends a line in a file.
pub(crate) fn network_name(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|name| !name.is_empty() && !name.contains(char::is_control))
}

impl fmt::Display for Network {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}", self.router, self.name)
    }
}

impl FromStr for Router {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let bytes: Result<Vec<u8>, _> = text.split(':').map(|byte| u8::from_str_radix(byte, 16)).collect();
        bytes.ok().and_then(|bytes| bytes.try_into().ok()).map(Self).ok_or(Invalid)
    }
}

impl fmt::Display for Router {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d, e, f] = self.0;
        write!(formatter, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
    }
}
