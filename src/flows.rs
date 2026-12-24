//! What apps exchange over UDP, which carries calls and games. It doesn't pass through Doorman, but pf counts it: each
//! flow has a state, which stays for 30 seconds or more after the last packet.
//!
//! The kernel hands out its table of states for the `DIOCGETSTATES` call. The offsets come from `struct pfsync_state` in
//! xnu, and are the same from macOS 13 to 26.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::AppPath;
use crate::rule::is_local;
use crate::sockets::{end, field};

const LENGTH: usize = 297;
const UDP: u8 = 17;
const IPV4: u8 = 2;

/// What an app exchanges with one address over UDP, such as in a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub id: u64,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    /// In both directions, since it began. The headers of the packets are a part of it.
    pub bytes: u64,
    /// Whether an app sends it to the internet right now. The local network costs no mobile data, and the tunnel of a VPN
    /// carries what has counted for the apps already.
    pub counts: bool,
}

/// Reads pf's table. The ways out are the interfaces that lead to the internet, for IPv4 and for IPv6.
pub fn flows(table: &[u8], [v4, v6]: [Option<&str>; 2]) -> Vec<Flow> {
    let flow = |state: &[u8; LENGTH]| {
        let [family, protocol] = [state[282], state[284]];
        if protocol != UDP {
            return None;
        }
        let interface = state[8..24].split(|byte| *byte == 0).next()?;
        let end = |address| end(state, address + 16, address, family == IPV4);
        let (local, remote) = (end(24)?, end(72)?);
        // The upper half comes first, and each half is as the processor keeps it.
        let half = |offset| Some(u64::from(u32::from_ne_bytes(field(state, offset)?)));
        let bytes = |offset| Some((half(offset)? << 32) + half(offset + 4)?);
        let way_out = if family == IPV4 { v4 } else { v6 };
        Some(Flow {
            id: u64::from_ne_bytes(field(state, 0)?),
            local,
            remote,
            bytes: bytes(260)? + bytes(268)?,
            counts: way_out.is_some_and(|name| name.as_bytes() == interface) && !is_local(remote.ip()),
        })
    };
    let (states, _) = table.as_chunks();
    states.iter().filter_map(flow).collect()
}

/// Adds what is new in each flow to the data of its app.
#[derive(Default)]
pub(crate) struct OpenFlows {
    /// Those of the last time, by their ID. None at first.
    last: Option<HashMap<u64, OpenFlow>>,
}

struct OpenFlow {
    flow: Flow,
    /// The inner one is None if nobody knows it, and the outer one until the flow counts.
    owner: Option<Option<Owner>>,
}

/// The app that a flow belongs to, and what its data adds up to.
pub(crate) struct Owner {
    pub(crate) app: AppPath,
    pub(crate) counter: Arc<AtomicU64>,
}

impl Flow {
    /// Whether it looks up the address of a host. Every app needs that, and one part of macOS does it for most of them.
    pub(crate) fn is_look_up(&self) -> bool {
        const DNS: u16 = 53;
        self.remote.port() == DNS
    }
}

impl OpenFlows {
    pub(crate) fn follow(&mut self, flows: Vec<Flow>, owner: impl Fn(&Flow) -> Option<Owner>) {
        let is_first_time = self.last.is_none();
        let mut last = self.last.take().unwrap_or_default();
        let follow = |flow: Flow| {
            let (before, mut known) = match last.remove(&flow.id) {
                Some(open) => (open.flow.bytes, open.owner),
                None if is_first_time => (flow.bytes, None), // what it had used before Doorman started isn't new
                None => (0, None),
            };
            if flow.counts
                && let Some(Owner { counter, .. }) = known.get_or_insert_with(|| owner(&flow))
            {
                counter.fetch_add(flow.bytes.saturating_sub(before), Ordering::Relaxed);
            }
            (flow.id, OpenFlow { flow, owner: known })
        };
        self.last = Some(flows.into_iter().map(follow).collect());
    }

    /// Those that count, with their apps.
    pub(crate) fn of_apps(&self) -> impl Iterator<Item = (&Flow, &AppPath)> {
        let open = self.last.iter().flat_map(HashMap::values).filter(|open| open.flow.counts);
        open.filter_map(|OpenFlow { flow, owner }| Some((flow, &owner.as_ref()?.as_ref()?.app)))
    }
}
