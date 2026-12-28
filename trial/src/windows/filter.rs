//! Windows' own filter (WFP). It decides about the connections of all programs, in the kernel.
//!
//! It asks groups of filters one after another. Within a group, the filter with the highest weight decides. If one group
//! permits a connection for good, those after it can't block it any more.

use std::ffi::c_void;
use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_PERMIT, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_FLAG_IS_LOOPBACK,
    FWP_CONDITION_VALUE0, FWP_IP_VERSION_V4, FWP_MATCH_EQUAL, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT8, FWP_UINT16,
    FWP_UINT32, FWP_UINT64, FWP_V4_ADDR_AND_MASK, FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK, FWP_VALUE0,
    FWPM_CONDITION_ALE_APP_ID, FWPM_CONDITION_FLAGS, FWPM_CONDITION_IP_LOCAL_INTERFACE, FWPM_CONDITION_IP_PROTOCOL,
    FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_CONDITION_IP_REMOTE_PORT, FWPM_ENGINE_COLLECT_NET_EVENTS,
    FWPM_ENGINE_NET_EVENT_MATCH_ANY_KEYWORDS, FWPM_FILTER_CONDITION0, FWPM_FILTER_FLAG_BOOTTIME,
    FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT, FWPM_FILTER_FLAG_PERSISTENT, FWPM_FILTER0, FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
    FWPM_NET_EVENT_KEYWORD_CLASSIFY_ALLOW, FWPM_NET_EVENT_SUBSCRIPTION0, FWPM_NET_EVENT_TYPE_CLASSIFY_ALLOW,
    FWPM_NET_EVENT_TYPE_CLASSIFY_DROP, FWPM_NET_EVENT5, FWPM_SESSION_FLAG_DYNAMIC, FWPM_SESSION0,
    FWPM_SUBLAYER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FwpmEngineClose0, FwpmEngineOpen0, FwpmEngineSetOption0,
    FwpmFilterAdd0, FwpmFilterDeleteByKey0, FwpmFilterGetById0, FwpmFreeMemory0, FwpmGetAppIdFromFileName0,
    FwpmNetEventSubscribe4, FwpmNetEventUnsubscribe0, FwpmSubLayerAdd0, FwpmSubLayerDeleteByKey0,
    FwpmSubLayerGetByKey0, FwpmTransactionBegin0, FwpmTransactionCommit0,
};
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::core::GUID;

use super::{check, wide};
use crate::packet::Ends;
use crate::routes::Prefix;

/// Doorman's group stays, even without any filter. Windows gives each weight only once: the group that comes first gets the
/// highest one, and the next one gets less. So Doorman's has to be there before that of a VPN, whose kill switch would block
/// all that goes to Doorman. The second number is for a new group, if the first one came too late.
const DOORMAN: [u128; 2] = [0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c01, 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c10];
const LASTING: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c02;
/// The numbers of the lasting filters follow this one.
const LASTING_FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e9000;
const MOST_LASTING_FILTERS: u128 = 1000;

const ALREADY_EXISTS: u32 = 0x8032_0009;
const FILTER_NOT_FOUND: u32 = 0x8032_0003;
const SUBLAYER_NOT_FOUND: u32 = 0x8032_0007;
const IN_USE: u32 = 0x8032_000a;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Another program can still block it, such as a VPN that lets nothing go around it.
    Permit,
    /// For good. This is only for what goes to Doorman itself, on this PC.
    PermitForGood,
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

/// A filter is for the connections that all of its conditions are true for.
#[derive(Clone)]
pub enum Condition {
    App(String),
    /// Through this adapter.
    Through(u64),
    WithinThisPc,
    To(Prefix),
    ToPort(u16),
    Protocol(u8),
}

pub struct Filters {
    engine: Engine,
    group: GUID,
    is_lasting: bool,
    count: u128,
}

impl Filters {
    /// Windows removes these filters when the program ends, whatever the reason. Each program has its own number. They come
    /// after Doorman's.
    pub fn while_running(number: u128) -> io::Result<Self> {
        let (engine, group) = (Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?, GUID::from_u128(number));
        engine.add_group(group, u16::MAX - 64, 0)?;
        Ok(Self { engine, group, is_lasting: false, count: 0 })
    }

    /// The same for Doorman, in the group that stays. Also returns whether that group comes first.
    pub fn of_doorman() -> io::Result<(Self, bool)> {
        let engine = Engine::open(0)?;
        let find = || -> io::Result<Vec<(u16, u128)>> {
            let weights = DOORMAN.iter().map(|&number| Ok((engine.weight_of(number)?, number)));
            let mut groups: Vec<(u16, u128)> = weights
                .collect::<io::Result<Vec<_>>>()?
                .into_iter()
                .filter_map(|(it, number)| Some((it?, number)))
                .collect();
            groups.sort();
            Ok(groups)
        };
        if find()?.last().is_none_or(|(weight, _)| *weight < u16::MAX) {
            // Perhaps the first place is free by now.
            for number in DOORMAN {
                engine.add_group(GUID::from_u128(number), u16::MAX, FWPM_SUBLAYER_FLAG_PERSISTENT)?;
            }
        }
        let mut groups = find()?;
        let (weight, number) = groups.pop().ok_or(io::ErrorKind::NotFound)?;
        for (_, other) in groups {
            engine.remove_group(other)?; // if it is still in use, then the next time
        }
        let engine = Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?;
        Ok((Self { engine, group: GUID::from_u128(number), is_lasting: false, count: 0 }, weight == u16::MAX))
    }

    /// These filters stay when the program ends, and when Windows starts again. They take the place of those before in one
    /// step. So there is always one of both, even if the program crashes right now.
    pub fn replace_lasting(fill: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<()> {
        let engine = Engine::open(0)?;
        engine.begin()?;
        engine.remove_lasting()?;
        let group = GUID::from_u128(LASTING);
        engine.add_group(group, u16::MAX - 16, FWPM_SUBLAYER_FLAG_PERSISTENT)?;
        let mut filters = Self { engine, group, is_lasting: true, count: 0 };
        fill(&mut filters)?;
        filters.engine.commit()
    }

    pub fn remove_lasting() -> io::Result<()> {
        let engine = Engine::open(0)?;
        engine.begin()?;
        engine.remove_lasting()?;
        engine.commit()
    }

    /// Nothing of Doorman is left. This is for when it doesn't run, such as when it gets uninstalled.
    pub fn forget() -> io::Result<()> {
        Self::remove_lasting()?;
        let engine = Engine::open(0)?;
        DOORMAN.into_iter().try_for_each(|number| engine.remove_group(number))
    }

    /// The weight goes from 0 to 15.
    pub fn add(
        &mut self,
        verdict: Verdict,
        weight: u8,
        direction: Direction,
        conditions: &[Condition],
    ) -> io::Result<()> {
        let is_for = |is_ipv4: bool| {
            !conditions.iter().any(|it| matches!(it, Condition::To(prefix) if prefix.address().is_ipv4() != is_ipv4))
        };
        let layers = match direction {
            Direction::Out => [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6],
            Direction::In => [FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6],
        };
        for (layer, is_ipv4) in layers.into_iter().zip([true, false]) {
            if is_for(is_ipv4) {
                let lifetime = if self.is_lasting { FWPM_FILTER_FLAG_PERSISTENT } else { 0 };
                self.add_to(layer, verdict, weight, lifetime, conditions)?;
                if self.is_lasting {
                    // While Windows starts, its filter service isn't there yet. These filters are for that time.
                    self.add_to(layer, verdict, weight, FWPM_FILTER_FLAG_BOOTTIME, conditions)?;
                }
            }
        }
        Ok(())
    }

    fn add_to(
        &mut self,
        layer: GUID,
        verdict: Verdict,
        weight: u8,
        lifetime: u32,
        conditions: &[Condition],
    ) -> io::Result<()> {
        let values = conditions.iter().map(Value::of).collect::<io::Result<Vec<Value>>>()?;
        let mut conditions: Vec<FWPM_FILTER_CONDITION0> = values.iter().map(Value::condition).collect();
        let mut name = wide("Doorman");
        // SAFETY: the empty structure is valid, and all that it points to lives longer than the call.
        unsafe {
            let mut filter: FWPM_FILTER0 = mem::zeroed();
            if self.is_lasting {
                if self.count == MOST_LASTING_FILTERS {
                    return Err(io::Error::other("too many lasting filters"));
                }
                filter.filterKey = GUID::from_u128(LASTING_FILTERS + self.count);
                self.count += 1;
            }
            filter.displayData.name = name.as_mut_ptr();
            filter.layerKey = layer;
            filter.subLayerKey = self.group;
            filter.weight.r#type = FWP_UINT8;
            filter.weight.Anonymous.uint8 = weight;
            filter.numFilterConditions = conditions.len() as u32;
            filter.filterCondition = conditions.as_mut_ptr();
            filter.flags = lifetime;
            filter.action.r#type = match verdict {
                Verdict::Permit => FWP_ACTION_PERMIT,
                Verdict::PermitForGood => {
                    filter.flags |= FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT;
                    FWP_ACTION_PERMIT
                }
                Verdict::Block => FWP_ACTION_BLOCK,
            };
            check(FwpmFilterAdd0(self.engine.0, &filter, ptr::null_mut(), ptr::null_mut()))
        }
    }
}

/// The value of a condition, in memory that stays where it is.
enum Value {
    App(AppId),
    Through(Box<u64>),
    WithinThisPc,
    ToIpv4(Box<FWP_V4_ADDR_AND_MASK>),
    ToIpv6(Box<FWP_V6_ADDR_AND_MASK>),
    ToPort(u16),
    Protocol(u8),
}

impl Value {
    fn of(condition: &Condition) -> io::Result<Self> {
        Ok(match condition {
            Condition::App(path) => Self::App(AppId::of(path)?),
            Condition::Through(luid) => Self::Through(Box::new(*luid)),
            Condition::WithinThisPc => Self::WithinThisPc,
            Condition::To(prefix) => match prefix.address() {
                IpAddr::V4(address) => Self::ToIpv4(Box::new(FWP_V4_ADDR_AND_MASK {
                    addr: address.into(),
                    mask: u32::MAX.checked_shl(32 - u32::from(prefix.length())).unwrap_or(0),
                })),
                IpAddr::V6(address) => Self::ToIpv6(Box::new(FWP_V6_ADDR_AND_MASK {
                    addr: address.octets(),
                    prefixLength: prefix.length(),
                })),
            },
            Condition::ToPort(port) => Self::ToPort(*port),
            Condition::Protocol(protocol) => Self::Protocol(*protocol),
        })
    }

    /// It points into this value.
    fn condition(&self) -> FWPM_FILTER_CONDITION0 {
        // SAFETY: the empty value is valid, and each kind gets the member that belongs to it.
        unsafe {
            let mut value: FWP_CONDITION_VALUE0 = mem::zeroed();
            let to = &mut value.Anonymous;
            let (field, matching, kind) = match self {
                Self::App(id) => {
                    to.byteBlob = id.0;
                    (FWPM_CONDITION_ALE_APP_ID, FWP_MATCH_EQUAL, FWP_BYTE_BLOB_TYPE)
                }
                Self::Through(luid) => {
                    to.uint64 = (&raw const **luid).cast_mut();
                    (FWPM_CONDITION_IP_LOCAL_INTERFACE, FWP_MATCH_EQUAL, FWP_UINT64)
                }
                Self::WithinThisPc => {
                    to.uint32 = FWP_CONDITION_FLAG_IS_LOOPBACK;
                    (FWPM_CONDITION_FLAGS, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT32)
                }
                Self::ToIpv4(prefix) => {
                    to.v4AddrMask = (&raw const **prefix).cast_mut();
                    (FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_MATCH_EQUAL, FWP_V4_ADDR_MASK)
                }
                Self::ToIpv6(prefix) => {
                    to.v6AddrMask = (&raw const **prefix).cast_mut();
                    (FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_MATCH_EQUAL, FWP_V6_ADDR_MASK)
                }
                Self::ToPort(port) => {
                    to.uint16 = *port;
                    (FWPM_CONDITION_IP_REMOTE_PORT, FWP_MATCH_EQUAL, FWP_UINT16)
                }
                Self::Protocol(protocol) => {
                    to.uint8 = *protocol;
                    (FWPM_CONDITION_IP_PROTOCOL, FWP_MATCH_EQUAL, FWP_UINT8)
                }
            };
            value.r#type = kind;
            FWPM_FILTER_CONDITION0 { fieldKey: field, matchType: matching, conditionValue: value }
        }
    }
}

/// How the filter knows a program: by its file.
struct AppId(*mut FWP_BYTE_BLOB);

impl AppId {
    fn of(path: &str) -> io::Result<Self> {
        let mut id = ptr::null_mut();
        // SAFETY: the path ends with a 0, and Windows hands over the id.
        check(unsafe { FwpmGetAppIdFromFileName0(wide(path).as_ptr(), &mut id) })?;
        Ok(Self(id))
    }
}

impl Drop for AppId {
    fn drop(&mut self) {
        // SAFETY: Windows has handed over this memory, and takes it back once.
        unsafe { FwpmFreeMemory0((&raw mut self.0).cast()) };
    }
}

struct Engine(HANDLE);

// SAFETY: Windows allows its use from any thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    fn open(flags: u32) -> io::Result<Self> {
        let mut engine = ptr::null_mut();
        // SAFETY: the empty session is valid, and Windows fills the handle.
        unsafe {
            let mut session: FWPM_SESSION0 = mem::zeroed();
            session.flags = flags;
            session.txnWaitTimeoutInMSec = 5_000;
            check(FwpmEngineOpen0(ptr::null(), RPC_C_AUTHN_DEFAULT as u32, ptr::null(), &session, &mut engine))?;
        }
        Ok(Self(engine))
    }

    /// What follows only counts from `commit` on, all of it at once. Without that, Windows takes it back.
    fn begin(&self) -> io::Result<()> {
        // SAFETY: the engine is open.
        check(unsafe { FwpmTransactionBegin0(self.0, 0) })
    }

    fn commit(&self) -> io::Result<()> {
        // SAFETY: the engine is open.
        check(unsafe { FwpmTransactionCommit0(self.0) })
    }

    fn remove_lasting(&self) -> io::Result<()> {
        for number in 0..MOST_LASTING_FILTERS {
            let key = GUID::from_u128(LASTING_FILTERS + number);
            // SAFETY: the engine is open.
            ignoring(FILTER_NOT_FOUND, unsafe { FwpmFilterDeleteByKey0(self.0, &key) })?;
        }
        self.remove_group(LASTING)
    }

    fn add_group(&self, group: GUID, weight: u16, flags: u32) -> io::Result<()> {
        let mut name = wide("Doorman");
        // SAFETY: the empty structure is valid, and all of it lives longer than the call.
        unsafe {
            let mut new: FWPM_SUBLAYER0 = mem::zeroed();
            new.subLayerKey = group;
            new.displayData.name = name.as_mut_ptr();
            new.flags = flags;
            new.weight = weight;
            ignoring(ALREADY_EXISTS, FwpmSubLayerAdd0(self.0, &new, ptr::null_mut()))
        }
    }

    /// It stays if it still has filters.
    fn remove_group(&self, number: u128) -> io::Result<()> {
        // SAFETY: the engine is open.
        match unsafe { FwpmSubLayerDeleteByKey0(self.0, &GUID::from_u128(number)) } {
            SUBLAYER_NOT_FOUND | IN_USE => Ok(()),
            result => check(result),
        }
    }

    /// None if there is no such group.
    fn weight_of(&self, number: u128) -> io::Result<Option<u16>> {
        // SAFETY: Windows hands over the group, and takes it back once.
        unsafe {
            let mut group: *mut FWPM_SUBLAYER0 = ptr::null_mut();
            let result = FwpmSubLayerGetByKey0(self.0, &GUID::from_u128(number), &mut group);
            let weight = group.as_ref().map(|group| group.weight);
            FwpmFreeMemory0((&raw mut group).cast());
            ignoring(SUBLAYER_NOT_FOUND, result)?;
            Ok(weight)
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the engine is open, and is closed once.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

fn ignoring(expected: u32, result: u32) -> io::Result<()> {
    if result == expected { Ok(()) } else { check(result) }
}

/// What the filter has decided about a connection.
#[derive(Clone, Debug)]
pub struct Decided {
    pub is_allowed: bool,
    /// Such as `\device\harddiskvolume3\windows\system32\curl.exe`.
    pub app: String,
    pub protocol: u8,
    pub ends: Ends,
    /// The filter that has blocked it, for `name_of`.
    pub filter: Option<u64>,
}

/// The names of a filter's group and of the filter itself, which their program has given them.
pub fn name_of(filter: u64) -> io::Result<String> {
    let engine = Engine::open(0)?;
    let name = |name: *const u16| {
        // SAFETY: Windows hands over texts that end with a 0.
        let length = (0..).take_while(|&at| !name.is_null() && unsafe { *name.add(at) } != 0).count();
        if length == 0 { "?".into() } else { String::from_utf16_lossy(unsafe { slice::from_raw_parts(name, length) }) }
    };
    // SAFETY: Windows hands over both structures, and takes them back once.
    unsafe {
        let mut found: *mut FWPM_FILTER0 = ptr::null_mut();
        check(FwpmFilterGetById0(engine.0, filter, &mut found))?;
        let mut group: *mut FWPM_SUBLAYER0 = ptr::null_mut();
        let result = check(FwpmSubLayerGetByKey0(engine.0, &(*found).subLayerKey, &mut group));
        let names =
            result.map(|()| format!("{}: {}", name((*group).displayData.name), name((*found).displayData.name)));
        FwpmFreeMemory0((&raw mut group).cast());
        FwpmFreeMemory0((&raw mut found).cast());
        names
    }
}

type Report = dyn Fn(Decided) + Send + Sync;

/// Tells about each connection as long as this value is there.
pub struct Watch {
    engine: Engine,
    events: HANDLE,
    report: *mut Box<Report>,
}

impl Watch {
    pub fn new(report: impl Fn(Decided) + Send + Sync + 'static) -> io::Result<Self> {
        let engine = Engine::open(0)?;
        let report: Box<Report> = Box::new(report);
        let mut watch = Self { engine, events: ptr::null_mut(), report: Box::into_raw(Box::new(report)) };
        // SAFETY: the empty structures are valid, and the report lives until the events have ended.
        unsafe {
            let mut value: FWP_VALUE0 = mem::zeroed();
            value.r#type = FWP_UINT32;
            value.Anonymous.uint32 = 1;
            check(FwpmEngineSetOption0(watch.engine.0, FWPM_ENGINE_COLLECT_NET_EVENTS, &value))?;
            value.Anonymous.uint32 = FWPM_NET_EVENT_KEYWORD_CLASSIFY_ALLOW;
            check(FwpmEngineSetOption0(watch.engine.0, FWPM_ENGINE_NET_EVENT_MATCH_ANY_KEYWORDS, &value))?;
            let subscription: FWPM_NET_EVENT_SUBSCRIPTION0 = mem::zeroed();
            check(FwpmNetEventSubscribe4(
                watch.engine.0,
                &subscription,
                Some(on_event),
                watch.report.cast(),
                &mut watch.events,
            ))?;
        }
        Ok(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: after the first call, Windows uses the report no more.
        unsafe {
            if !self.events.is_null() {
                FwpmNetEventUnsubscribe0(self.engine.0, self.events);
            }
            drop(Box::from_raw(self.report));
        }
    }
}

unsafe extern "system" fn on_event(report: *mut c_void, event: *const FWPM_NET_EVENT5) {
    // SAFETY: Windows hands over the event, and what the subscription has given it.
    let (report, event) = unsafe { (&*report.cast::<Box<Report>>(), &*event) };
    let is_allowed = match event.r#type {
        FWPM_NET_EVENT_TYPE_CLASSIFY_ALLOW => true,
        FWPM_NET_EVENT_TYPE_CLASSIFY_DROP => false,
        _ => return,
    };
    // SAFETY: an event of this kind has these details.
    let filter =
        unsafe { (!is_allowed).then(|| event.Anonymous.classifyDrop.as_ref().map(|drop| drop.filterId)) }.flatten();
    let header = &event.header;
    // SAFETY: the version says which addresses these are, and the id has as many bytes as it says.
    let (local, remote, app) = unsafe {
        let (local, remote): (IpAddr, IpAddr) = if header.ipVersion == FWP_IP_VERSION_V4 {
            (IpAddr::V4(header.Anonymous1.localAddrV4.into()), IpAddr::V4(header.Anonymous2.remoteAddrV4.into()))
        } else {
            (
                IpAddr::V6(header.Anonymous1.localAddrV6.byteArray16.into()),
                IpAddr::V6(header.Anonymous2.remoteAddrV6.byteArray16.into()),
            )
        };
        let id = if header.appId.data.is_null() {
            &[]
        } else {
            slice::from_raw_parts(header.appId.data, header.appId.size as usize)
        };
        (local, remote, id)
    };
    let app: Vec<u16> = app.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    report(Decided {
        is_allowed,
        app: String::from_utf16_lossy(&app).trim_end_matches('\0').to_string(),
        protocol: header.ipProtocol,
        ends: Ends {
            source: SocketAddr::new(local, header.localPort),
            destination: SocketAddr::new(remote, header.remotePort),
        },
        filter,
    });
}
