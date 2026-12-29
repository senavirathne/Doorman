//! Windows' own filter (WFP). It decides about the connections of all programs, in the kernel.
//!
//! It asks groups of filters one after another. Within a group, the filter with the highest weight decides. If a group blocks
//! a connection, that is final. If one permits it for good, those after it can't block it any more.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_PERMIT, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_FLAG_IS_LOOPBACK,
    FWP_CONDITION_VALUE0, FWP_FILTER_ENUM_FLAG_INCLUDE_BOOTTIME, FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
    FWP_FILTER_ENUM_OVERLAPPING, FWP_IP_VERSION_V4, FWP_MATCH_EQUAL, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT8, FWP_UINT16,
    FWP_UINT32, FWP_UINT64, FWP_V4_ADDR_AND_MASK, FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK, FWP_VALUE0,
    FWPM_CONDITION_ALE_APP_ID, FWPM_CONDITION_FLAGS, FWPM_CONDITION_IP_LOCAL_INTERFACE, FWPM_CONDITION_IP_PROTOCOL,
    FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_CONDITION_IP_REMOTE_PORT, FWPM_ENGINE_COLLECT_NET_EVENTS,
    FWPM_ENGINE_NET_EVENT_MATCH_ANY_KEYWORDS, FWPM_FILTER_CONDITION0, FWPM_FILTER_ENUM_TEMPLATE0,
    FWPM_FILTER_FLAG_BOOTTIME, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT, FWPM_FILTER_FLAG_PERSISTENT, FWPM_FILTER0,
    FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6, FWPM_NET_EVENT_KEYWORD_CLASSIFY_ALLOW, FWPM_NET_EVENT_SUBSCRIPTION0,
    FWPM_NET_EVENT_TYPE_CLASSIFY_ALLOW, FWPM_NET_EVENT_TYPE_CLASSIFY_DROP, FWPM_NET_EVENT5, FWPM_SESSION_FLAG_DYNAMIC,
    FWPM_SESSION0, FWPM_SUBLAYER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FwpmEngineClose0, FwpmEngineOpen0,
    FwpmEngineSetOption0, FwpmFilterAdd0, FwpmFilterCreateEnumHandle0, FwpmFilterDeleteById0,
    FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0, FwpmFilterGetById0, FwpmFreeMemory0, FwpmGetAppIdFromFileName0,
    FwpmNetEventSubscribe4, FwpmNetEventUnsubscribe0, FwpmSubLayerAdd0, FwpmSubLayerCreateEnumHandle0,
    FwpmSubLayerDeleteByKey0, FwpmSubLayerDestroyEnumHandle0, FwpmSubLayerEnum0, FwpmSubLayerGetByKey0,
    FwpmTransactionBegin0, FwpmTransactionCommit0,
};
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::core::GUID;

use super::{check, wide};
use crate::packet::Ends;
use crate::routes::Prefix;

/// Doorman's groups come first and stay, also without any filter in them. Windows gives each place only once. So Doorman takes
/// them before the service of a VPN can. Else its kill switch would come first, and block all that goes to Doorman.
const PLACES: usize = 16;
/// The number of the first one. Those of the others follow it.
const DOORMAN: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5ea000;
const LAYERS: [GUID; 4] = [
    FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
];

const ALREADY_EXISTS: u32 = 0x8032_0009;
const SUBLAYER_NOT_FOUND: u32 = 0x8032_0007;

/// One of Doorman's groups.
#[derive(Clone, Copy)]
pub enum Place {
    /// For what Doorman blocks, whatever others permit.
    First,
    /// For the copies of what others have, one place for each of their groups.
    Copy(usize),
    /// For all the rest, after everybody else has had a say.
    Last,
}

impl Place {
    pub const COPIES: usize = PLACES - 2;

    fn number(self) -> u128 {
        let place = match self {
            Self::First => 0,
            Self::Copy(number) => 1 + number,
            Self::Last => PLACES - 1,
        };
        DOORMAN + place as u128
    }
}

pub(super) fn is_own(group: u128) -> bool {
    (DOORMAN..DOORMAN + PLACES as u128).contains(&group)
}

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
    pub(super) engine: Engine,
    pub(super) group: GUID,
    is_lasting: bool,
}

impl Filters {
    /// Windows removes these filters when the program ends, whatever the reason. Each program has its own number. They come
    /// after Doorman's.
    pub fn while_running(number: u128) -> io::Result<Self> {
        let (engine, group) = (Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?, GUID::from_u128(number));
        engine.add_group(group, u16::MAX - 64, 0)?;
        Ok(Self { engine, group, is_lasting: false })
    }

    /// The same for Doorman, in its own places. They only count from `commit` on, all of them at once.
    pub fn of_doorman() -> io::Result<Self> {
        let engine = Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?;
        engine.begin()?;
        Ok(Self { engine, group: GUID::from_u128(Place::Last.number()), is_lasting: false })
    }

    /// These stay when the program ends, and when Windows starts again. From `commit` on, they take the place of those
    /// before in one step. So there is always one of both, even if the program crashes right now.
    pub fn lasting() -> io::Result<Self> {
        let engine = Engine::open(0)?;
        engine.begin()?;
        engine
            .own_filters()?
            .iter()
            .filter(|filter| is_lasting(filter))
            .try_for_each(|filter| engine.remove(filter))?;
        Ok(Self { engine, group: GUID::from_u128(Place::Last.number()), is_lasting: true })
    }

    pub fn commit(&self) -> io::Result<()> {
        self.engine.commit()
    }

    /// What gets added next belongs there.
    pub fn go_to(&mut self, place: Place) {
        self.group = GUID::from_u128(place.number());
    }

    /// Takes the first places for Doorman, if they are free. The service of a VPN can also want them, and keep them all the
    /// time. So Doorman does this before anything else. Once it has them, it keeps them, also after a restart of Windows.
    /// Returns whether Doorman comes first.
    pub fn take_places() -> io::Result<bool> {
        let engine = Engine::open(0)?;
        let first = |groups: &HashMap<u128, u16>| groups.get(&Place::First.number()) == Some(&u16::MAX);
        let groups = engine.groups()?;
        let is_complete = groups.keys().filter(|group| is_own(**group)).count() == PLACES;
        let is_taken = groups.iter().any(|(group, weight)| *weight == u16::MAX && !is_own(*group));
        if is_complete && (first(&groups) || is_taken) {
            return Ok(first(&groups));
        }
        engine.renew_places()?;
        Ok(first(&engine.groups()?))
    }

    /// Nothing of Doorman is left. This is for when it doesn't run, such as when it gets uninstalled.
    pub fn forget() -> io::Result<()> {
        let engine = Engine::open(0)?;
        engine.begin()?;
        engine.own_filters()?.iter().try_for_each(|filter| engine.remove(filter))?;
        engine.remove_places()?;
        engine.commit()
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
            self.engine.add(&filter)
        }
    }
}

/// The value of a condition, in memory that stays where it is.
pub(super) enum Value {
    App(AppId),
    Through(Box<u64>),
    WithinThisPc,
    ToIpv4(Box<FWP_V4_ADDR_AND_MASK>),
    ToIpv6(Box<FWP_V6_ADDR_AND_MASK>),
    ToPort(u16),
    Protocol(u8),
}

impl Value {
    pub(super) fn of(condition: &Condition) -> io::Result<Self> {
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
    pub(super) fn condition(&self) -> FWPM_FILTER_CONDITION0 {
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
pub(super) struct AppId(*mut FWP_BYTE_BLOB);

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

pub(super) struct Engine(HANDLE);

// SAFETY: Windows allows its use from any thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    pub(super) fn open(flags: u32) -> io::Result<Self> {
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

    pub(super) fn handle(&self) -> HANDLE {
        self.0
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

    pub(super) fn add(&self, filter: &FWPM_FILTER0) -> io::Result<()> {
        // SAFETY: the engine is open, and Windows only reads the filter.
        check(unsafe { FwpmFilterAdd0(self.0, filter, ptr::null_mut(), ptr::null_mut()) })
    }

    fn remove(&self, filter: &FWPM_FILTER0) -> io::Result<()> {
        // SAFETY: the engine is open.
        check(unsafe { FwpmFilterDeleteById0(self.0, filter.filterId) })
    }

    /// All filters for one kind of decision.
    pub(super) fn filters(&self, layer: GUID) -> io::Result<Found> {
        // SAFETY: the empty template is valid. Windows hands over an array with so many filters.
        unsafe {
            let mut template: FWPM_FILTER_ENUM_TEMPLATE0 = mem::zeroed();
            template.layerKey = layer;
            template.enumType = FWP_FILTER_ENUM_OVERLAPPING;
            template.flags = FWP_FILTER_ENUM_FLAG_INCLUDE_BOOTTIME | FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED;
            template.actionMask = u32::MAX;
            let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut(), 0);
            check(FwpmFilterCreateEnumHandle0(self.0, &template, &mut search))?;
            let result = check(FwpmFilterEnum0(self.0, search, u32::MAX, &mut found, &mut count));
            FwpmFilterDestroyEnumHandle0(self.0, search);
            result.map(|()| Found { filters: found, count: count as usize })
        }
    }

    fn own_filters(&self) -> io::Result<OwnFilters> {
        LAYERS.into_iter().map(|layer| self.filters(layer)).collect::<io::Result<_>>().map(OwnFilters)
    }

    /// The weight of each group.
    pub(super) fn groups(&self) -> io::Result<HashMap<u128, u16>> {
        // SAFETY: Windows hands over an array with so many groups, and takes it back once.
        unsafe {
            let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut::<*mut FWPM_SUBLAYER0>(), 0);
            check(FwpmSubLayerCreateEnumHandle0(self.0, ptr::null(), &mut search))?;
            let result = check(FwpmSubLayerEnum0(self.0, search, u32::MAX, &mut found, &mut count));
            FwpmSubLayerDestroyEnumHandle0(self.0, search);
            result?;
            let groups = (0..count as usize).map(|at| &**found.add(at));
            let groups = groups.map(|group| (number(&group.subLayerKey), group.weight)).collect();
            FwpmFreeMemory0((&raw mut found).cast());
            Ok(groups)
        }
    }

    /// One after another, as high as they get. All of it happens in one step, and the lasting filters go on.
    fn renew_places(&self) -> io::Result<()> {
        self.begin()?;
        let filters = self.own_filters()?;
        filters.iter().try_for_each(|filter| self.remove(filter))?;
        self.remove_places()?;
        for place in 0..PLACES as u128 {
            self.add_group(GUID::from_u128(DOORMAN + place), u16::MAX, FWPM_SUBLAYER_FLAG_PERSISTENT)?;
        }
        filters.iter().filter(|filter| is_lasting(filter)).try_for_each(|filter| self.add(filter))?;
        self.commit()
    }

    fn remove_places(&self) -> io::Result<()> {
        (0..PLACES as u128).try_for_each(|place| {
            // SAFETY: the engine is open.
            ignoring(SUBLAYER_NOT_FOUND, unsafe { FwpmSubLayerDeleteByKey0(self.0, &GUID::from_u128(DOORMAN + place)) })
        })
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
}

/// Filters in memory that Windows has handed over.
pub(super) struct Found {
    filters: *mut *mut FWPM_FILTER0,
    count: usize,
}

impl Found {
    pub(super) fn iter(&self) -> impl Iterator<Item = &FWPM_FILTER0> {
        // SAFETY: there are so many, and they stay until this value goes.
        (0..self.count).map(|at| unsafe { &**self.filters.add(at) })
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        // SAFETY: Windows has handed over this memory, and takes it back once.
        unsafe { FwpmFreeMemory0((&raw mut self.filters).cast()) };
    }
}

struct OwnFilters(Vec<Found>);

impl OwnFilters {
    fn iter(&self) -> impl Iterator<Item = &FWPM_FILTER0> {
        self.0.iter().flat_map(Found::iter).filter(|filter| is_own(number(&filter.subLayerKey)))
    }
}

fn is_lasting(filter: &FWPM_FILTER0) -> bool {
    filter.flags & (FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_BOOTTIME) != 0
}

pub(super) fn number(id: &GUID) -> u128 {
    let first = u128::from(id.data1) << 96 | u128::from(id.data2) << 80 | u128::from(id.data3) << 64;
    first | u128::from(u64::from_be_bytes(id.data4))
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

/// All groups that decide about new connections over IPv4, in the order in which Windows asks them.
pub fn groups() -> io::Result<String> {
    let engine = Engine::open(0)?;
    let (weights, found) = (engine.groups()?, engine.filters(LAYERS[0])?);
    let mut groups: BTreeMap<(Reverse<u16>, u128), [usize; 3]> = BTreeMap::new();
    for filter in found.iter() {
        let group = number(&filter.subLayerKey);
        let action = match filter.action.r#type {
            FWP_ACTION_PERMIT => 0,
            FWP_ACTION_BLOCK => 1,
            _ => 2,
        };
        let weight = weights.get(&group).copied().unwrap_or_default();
        groups.entry((Reverse(weight), group)).or_default()[action] += 1;
    }
    let lines = groups.iter().map(|((Reverse(weight), group), [permit, block, other])| {
        let by = if is_own(*group) { "Doorman" } else { "others" };
        format!("{weight:04x} {group:032x} {by}: {permit} permit, {block} block, {other} other\n")
    });
    Ok(lines.collect())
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
