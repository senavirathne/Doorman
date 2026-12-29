//! What apps exchange over UDP, which carries calls and games. It doesn't pass through Doorman, but pf counts it: each
//! flow has a state, which stays for 30 seconds or more after the last packet.
//!
//! The kernel hands out its table of states for the `DIOCGETSTATES` call. The offsets come from `struct pfsync_state` in
//! xnu, and are the same from macOS 13 to 26.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::AppPath;
use crate::rule::is_local;
use crate::sockets::{end, field};

const LENGTH: usize = 297;
const TCP: u8 = 6;
const UDP: u8 = 17;
const IPV4: u8 = 2;
/// The name that pf gives to a state that belongs to no interface, from xnu's <bsd/net/pf_if.c>.
const ALL: &str = "ALL";

/// What an app exchanges with one address over UDP, such as in a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub id: u64,
    /// Where it leaves this Mac, such as `en0`.
    pub interface: String,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    /// In both directions, since it began. The headers of the packets are a part of it.
    pub bytes: u64,
    /// Whether its data counts. The local network costs no mobile data, and the tunnel of a VPN carries what has counted
    /// for the apps already.
    pub counts: bool,
}

/// Reads pf's table. The ways out are the interfaces that lead to the internet, for IPv4 and for IPv6. QUIC isn't there,
/// because Doorman refuses it.
pub fn flows(table: &[u8], [v4, v6]: [Option<&str>; 2]) -> Vec<Flow> {
    let flow = |state: &[u8; LENGTH]| {
        let [family, protocol] = [state[282], state[284]];
        if protocol != UDP {
            return None;
        }
        let interface = std::str::from_utf8(state[8..24].split(|byte| *byte == 0).next()?).ok()?;
        if interface == ALL {
            return None;
        }
        let (local, remote) = ends(state)?;
        // The upper half comes first, and each half is as the processor keeps it.
        let half = |offset| Some(u64::from(u32::from_ne_bytes(field(state, offset)?)));
        let bytes = |offset| Some((half(offset)? << 32) + half(offset + 4)?);
        let way_out = if family == IPV4 { v4 } else { v6 };
        Some(Flow {
            id: u64::from_ne_bytes(field(state, 0)?),
            interface: interface.to_string(),
            local,
            remote,
            bytes: bytes(260)? + bytes(268)?,
            counts: way_out == Some(interface) && !is_local(remote.ip()),
        })
    };
    let (states, _) = table.as_chunks();
    states.iter().filter_map(flow).collect()
}

/// A TCP connection that an app has opened while Doorman wasn't running, such as during an update. It goes past Doorman
/// until it ends.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OlderConnection {
    pub app: AppPath,
    pub local: SocketAddr,
    pub remote: SocketAddr,
}

/// What pf has to stop, because it doesn't pass through Doorman.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stopped {
    pub flows: HashMap<AppPath, Vec<Flow>>,
    pub connections: HashSet<OlderConnection>,
}

/// The TCP connections in pf's table, each by this Mac's end and the other one. pf has sent all of them to Doorman.
pub fn connections(table: &[u8]) -> HashSet<(SocketAddr, SocketAddr)> {
    let (states, _) = table.as_chunks();
    states.iter().filter(|state: &&[u8; LENGTH]| state[284] == TCP).filter_map(ends).collect()
}

/// This Mac's end, and the other one.
fn ends(state: &[u8; LENGTH]) -> Option<(SocketAddr, SocketAddr)> {
    let end = |address| end(state, address + 16, address, state[282] == IPV4);
    Some((end(24)?, end(72)?))
}

impl Flow {
    pub fn is_local(&self) -> bool {
        is_local(self.remote.ip())
    }

    /// Whether both come from the same port, and lead either to the internet or to the own network. pf stops them together.
    pub fn shares_way_with(&self, other: &Self) -> bool {
        self.local.port() == other.local.port() && self.is_local() == other.is_local()
    }

    /// Whether it looks for a host, or for devices nearby. Every app needs that. One part of macOS does it for most of
    /// them, and shares its port with the others.
    pub(crate) fn is_search(&self) -> bool {
        const DNS: u16 = 53;
        const MULTICAST_DNS: u16 = 5353;
        let to = self.remote.ip();
        let is_to_all_nearby = to.is_multicast() || to == IpAddr::V4(Ipv4Addr::BROADCAST);
        let is_to_one_nearby = self.is_local() && self.local.port() == MULTICAST_DNS;
        self.remote.port() == DNS || is_to_all_nearby || is_to_one_nearby
    }
}

/// The flows of the last look, and whose they are.
#[derive(Default)]
pub(crate) struct OpenFlows {
    /// By their ID. None before the first look.
    last: Option<HashMap<u64, OpenFlow>>,
}

struct OpenFlow {
    flow: Flow,
    /// None if nobody knows it.
    app: Option<AppPath>,
}

impl OpenFlows {
    /// Counts what is new in each flow for its app.
    pub(crate) fn follow(
        &mut self,
        flows: Vec<Flow>,
        app_of: impl Fn(&Flow) -> Option<AppPath>,
        count: impl Fn(&AppPath, u64),
    ) {
        let is_first_time = self.last.is_none();
        let mut last = self.last.take().unwrap_or_default();
        let follow = |flow: Flow| {
            let (before, app) = match last.remove(&flow.id) {
                Some(open) => (open.flow.bytes, open.app),
                None if is_first_time => (flow.bytes, app_of(&flow)), // what it had used before Doorman started isn't new
                None => (0, app_of(&flow)),
            };
            if let Some(app) = app.as_ref().filter(|_| flow.counts) {
                count(app, flow.bytes.saturating_sub(before));
            }
            (flow.id, OpenFlow { flow, app })
        };
        self.last = Some(flows.into_iter().map(follow).collect());
    }

    /// Those that rules can stop, with their apps.
    pub(crate) fn of_apps(&self) -> impl Iterator<Item = (&AppPath, &Flow)> {
        let open = self.last.iter().flat_map(HashMap::values).filter(|open| !open.flow.is_search());
        open.filter_map(|OpenFlow { flow, app }| Some((app.as_ref()?, flow)))
    }
}
