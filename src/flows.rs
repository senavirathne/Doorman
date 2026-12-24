//! What apps exchange over UDP, which carries calls and games. It doesn't pass through Doorman, but pf counts it: each
//! flow has a state, which stays for 30 seconds or more after the last packet.
//!
//! The kernel hands out its table of states for the `DIOCGETSTATES` call. The offsets come from `struct pfsync_state` in
//! xnu, and are the same from macOS 13 to 26.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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
    bytes: u64,
    /// The inner one is None if nobody knows the app, and the outer one until the flow counts.
    counter: Option<Option<Arc<AtomicU64>>>,
}

impl OpenFlows {
    pub(crate) fn follow(&mut self, flows: Vec<Flow>, counter: impl Fn(&Flow) -> Option<Arc<AtomicU64>>) {
        let is_first_time = self.last.is_none();
        let mut last = self.last.take().unwrap_or_default();
        let follow = |flow: Flow| {
            // What it had used before Doorman started isn't new.
            let before = if is_first_time { flow.bytes } else { 0 };
            let mut open = last.remove(&flow.id).unwrap_or(OpenFlow { bytes: before, counter: None });
            if flow.counts
                && let Some(counter) = open.counter.get_or_insert_with(|| counter(&flow))
            {
                counter.fetch_add(flow.bytes.saturating_sub(open.bytes), Ordering::Relaxed);
            }
            open.bytes = flow.bytes;
            (flow.id, open)
        };
        self.last = Some(flows.into_iter().map(follow).collect());
    }
}
