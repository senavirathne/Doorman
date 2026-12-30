//! Windows' own filter (WFP). It decides about the connections of all programs, in the kernel.
//!
//! It asks groups of filters one after another. Within a group, the filter with the highest weight decides. If a group blocks
//! a connection, that is final. If one permits it for good, those after it can't block it any more. That only works for the
//! first group that permits it, whatever Microsoft's documentation says.
//!
//! Doorman never holds the lock of the filter, so it has no transactions (`FwpmTransactionBegin0`). If a program gets killed
//! while it holds the lock, Windows can wait for itself, for up to an hour. Then nobody can change a filter, not even Windows'
//! own firewall.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::IpHelper::GetCurrentThreadCompartmentId;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_PERMIT, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_FLAG_IS_LOOPBACK,
    FWP_CONDITION_VALUE0, FWP_FILTER_ENUM_FLAG_INCLUDE_BOOTTIME, FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
    FWP_FILTER_ENUM_OVERLAPPING, FWP_IP_VERSION_V4, FWP_MATCH_EQUAL, FWP_MATCH_FLAGS_ALL_SET, FWP_MATCH_NOT_EQUAL,
    FWP_SECURITY_DESCRIPTOR_TYPE, FWP_UINT8, FWP_UINT16, FWP_UINT32, FWP_UINT64, FWP_V4_ADDR_AND_MASK,
    FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK, FWP_VALUE0, FWPM_CONDITION_ALE_APP_ID,
    FWPM_CONDITION_ALE_USER_ID, FWPM_CONDITION_COMPARTMENT_ID, FWPM_CONDITION_FLAGS,
    FWPM_CONDITION_IP_DESTINATION_ADDRESS, FWPM_CONDITION_IP_FORWARD_INTERFACE, FWPM_CONDITION_IP_LOCAL_INTERFACE,
    FWPM_CONDITION_IP_LOCAL_PORT, FWPM_CONDITION_IP_PROTOCOL, FWPM_CONDITION_IP_REMOTE_ADDRESS,
    FWPM_CONDITION_IP_REMOTE_PORT, FWPM_ENGINE_COLLECT_NET_EVENTS, FWPM_ENGINE_NET_EVENT_MATCH_ANY_KEYWORDS,
    FWPM_FILTER_CONDITION0, FWPM_FILTER_ENUM_TEMPLATE0, FWPM_FILTER_FLAG_BOOTTIME, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT,
    FWPM_FILTER_FLAG_PERSISTENT, FWPM_FILTER0, FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6, FWPM_LAYER_IPFORWARD_V4,
    FWPM_LAYER_IPFORWARD_V6, FWPM_NET_EVENT_KEYWORD_CLASSIFY_ALLOW, FWPM_NET_EVENT_SUBSCRIPTION0,
    FWPM_NET_EVENT_TYPE_CLASSIFY_ALLOW, FWPM_NET_EVENT_TYPE_CLASSIFY_DROP, FWPM_NET_EVENT5, FWPM_SESSION_FLAG_DYNAMIC,
    FWPM_SESSION0, FWPM_SUBLAYER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FwpmEngineClose0, FwpmEngineOpen0,
    FwpmEngineSetOption0, FwpmFilterAdd0, FwpmFilterCreateEnumHandle0, FwpmFilterDeleteById0,
    FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0, FwpmFilterGetById0, FwpmFreeMemory0, FwpmGetAppIdFromFileName0,
    FwpmNetEventSubscribe4, FwpmNetEventUnsubscribe0, FwpmSubLayerAdd0, FwpmSubLayerCreateEnumHandle0,
    FwpmSubLayerDeleteByKey0, FwpmSubLayerDestroyEnumHandle0, FwpmSubLayerEnum0, FwpmSubLayerGetByKey0,
};
use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::core::GUID;

use super::rights::Rights;
use super::{check, text, wide};
use crate::packet::Ends;
use crate::routes::Prefix;

/// Doorman's group comes first and stays, also without any filter in it. Windows gives each place only once. So Doorman takes
/// the first one before the service of a VPN can. Else its kill switch would come first, and block all that goes to Doorman.
/// The second number is for a new group, if the first one came too late.
const DOORMAN: [u128; 2] = [0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c01, 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c10];
/// Doorman's rules have a group of their own, right after that. Within one group, an "allow" ends the search, so nobody would ask
/// what others say about the connection.
pub(super) const RULES: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c20;
const LAYERS: [GUID; 6] = [
    FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
    FWPM_LAYER_IPFORWARD_V4,
    FWPM_LAYER_IPFORWARD_V6,
];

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
    /// Each packet that this PC passes on for others, such as for a virtual machine or for a device at its hotspot. Windows
    /// only knows where it goes, and through which adapter.
    Forwarded,
}

/// A filter is for the connections that all of its conditions are true for.
#[derive(Clone)]
pub enum Condition {
    App(String),
    /// This one runs the program. It is the text of an identifier, such as `S-1-5-18` for Windows itself.
    User(String),
    /// Through this adapter.
    Through(u64),
    WithinThisPc,
    /// In a container. Each one has a network of its own, but Windows' filter sees its connections too.
    InContainer,
    To(Prefix),
    ToPort(u16),
    /// The app's own port.
    FromPort(u16),
    Protocol(u8),
}

pub struct Filters {
    engine: Engine,
    group: GUID,
    is_lasting: bool,
    /// Counts down, so that each set of filters comes after the ones before it.
    generation: u64,
}

const GENERATION_BITS: u32 = 36;
const POSITION_BITS: u32 = 24;

fn is_doormans(group: u128) -> bool {
    group == RULES || DOORMAN.contains(&group)
}

impl Filters {
    /// Windows removes these filters when the program ends, whatever the reason. Each program has its own number. The group with
    /// the highest place comes first. That is Doorman's, unless somebody else has had this place before.
    pub fn while_running(number: u128, place: u16) -> io::Result<Self> {
        let (engine, group) = (Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?, GUID::from_u128(number));
        engine.add_group(group, place, 0)?;
        Ok(Self { engine, group, is_lasting: false, generation: 0 })
    }

    /// The same for Doorman, in its group. If there are some already, then the new ones come after them, and only decide once
    /// those are gone. So all filters change in one step.
    pub fn of_doorman(group: u128, before: Option<&Self>) -> io::Result<Self> {
        let generation = before.map_or(1 << GENERATION_BITS, |before| before.generation) - 1;
        let engine = Engine::open(FWPM_SESSION_FLAG_DYNAMIC)?;
        Ok(Self { engine, group: GUID::from_u128(group), is_lasting: false, generation })
    }

    /// These stay when the program ends, and when Windows starts again. The ones before only go once all the new ones are
    /// there. So nothing gets out if the program crashes right now.
    ///
    /// The function gets those for Doorman's group, and those for its rules.
    pub fn replace_lasting(group: u128, fill: impl FnOnce([&Self; 2]) -> io::Result<()>) -> io::Result<()> {
        let engine = Engine::open(0)?;
        let before = engine.own_filters()?;
        let new = |group| -> io::Result<Self> {
            Ok(Self { engine: Engine::open(0)?, group: GUID::from_u128(group), is_lasting: true, generation: 0 })
        };
        fill([&new(group)?, &new(RULES)?])?;
        before.iter().filter(|filter| is_lasting(filter)).try_for_each(|filter| engine.remove(filter.filterId))
    }

    pub fn remove_lasting() -> io::Result<()> {
        Self::replace_lasting(DOORMAN[0], |_| Ok(()))
    }

    /// Takes the first place for Doorman's group, if it is free. The service of a VPN can also want it, and keep it all the
    /// time. So Doorman does this before anything else. Once it has the first place, it keeps it, also after a restart of
    /// Windows. Returns the group, and whether it comes first.
    pub fn take_place() -> io::Result<(u128, bool)> {
        let engine = Engine::open(0)?;
        // A group that is there already keeps its place. The other one gets the first place, if that is free by now.
        for number in DOORMAN {
            engine.add_group(GUID::from_u128(number), u16::MAX, FWPM_SUBLAYER_FLAG_PERSISTENT)?;
        }
        engine.add_group(GUID::from_u128(RULES), u16::MAX - 1, FWPM_SUBLAYER_FLAG_PERSISTENT)?;
        let groups = engine.groups()?;
        let [mut best, mut other] = DOORMAN;
        if groups.get(&other) > groups.get(&best) {
            mem::swap(&mut best, &mut other);
        }
        engine.remove_group(other)?; // if it is still in use, then the next time
        Ok((best, groups.get(&best) == Some(&u16::MAX)))
    }

    /// Nothing of Doorman is left. This is for when it doesn't run, such as when it gets uninstalled.
    pub fn forget() -> io::Result<()> {
        let engine = Engine::open(0)?;
        engine.own_filters()?.iter().try_for_each(|filter| engine.remove(filter.filterId))?;
        DOORMAN.into_iter().chain([RULES]).try_for_each(|number| engine.remove_group(number))
    }

    /// Whether they stay when the program ends.
    pub fn are_lasting(&self) -> bool {
        self.is_lasting
    }

    /// The highest of the levels decides, from 15 to 0.
    pub fn add(&self, verdict: Verdict, level: u8, direction: Direction, conditions: &[Condition]) -> io::Result<()> {
        self.add_at(verdict, (level, 0), direction, conditions).map(drop)
    }

    /// Within a level, the highest position decides. Of several conditions of the same kind, one has to be true. Returns the
    /// numbers of the filters.
    pub fn add_at(
        &self,
        verdict: Verdict,
        place: (u8, u32),
        direction: Direction,
        conditions: &[Condition],
    ) -> io::Result<Vec<u64>> {
        let mut numbers = Vec::new();
        let is_for = |is_ipv4: bool| {
            !conditions.iter().any(|it| matches!(it, Condition::To(prefix) if prefix.address().is_ipv4() != is_ipv4))
        };
        let layers = match direction {
            Direction::Out => [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6],
            Direction::In => [FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6],
            Direction::Forwarded => [FWPM_LAYER_IPFORWARD_V4, FWPM_LAYER_IPFORWARD_V6],
        };
        let values = conditions.iter().map(Value::of).collect::<io::Result<Vec<Value>>>()?;
        let mut conditions: Vec<FWPM_FILTER_CONDITION0> =
            values.iter().map(|value| value.condition(direction)).collect();
        for (layer, is_ipv4) in layers.into_iter().zip([true, false]) {
            if is_for(is_ipv4) {
                let lifetime = if self.is_lasting { FWPM_FILTER_FLAG_PERSISTENT } else { 0 };
                numbers.push(self.add_with("Doorman", verdict, place, layer, lifetime, &mut conditions)?);
                if self.is_lasting {
                    // While Windows starts, its filter service isn't there yet. These filters are for that time.
                    self.add_with("Doorman", verdict, place, layer, FWPM_FILTER_FLAG_BOOTTIME, &mut conditions)?;
                }
            }
        }
        Ok(numbers)
    }

    /// For conditions the way that Windows has them. Within a level, the highest position decides. Returns the number of the
    /// filter.
    pub(super) fn add_with(
        &self,
        name: &str,
        verdict: Verdict,
        (level, position): (u8, u32),
        layer: GUID,
        lifetime: u32,
        conditions: &mut [FWPM_FILTER_CONDITION0],
    ) -> io::Result<u64> {
        let mut name = wide(name);
        let mut weight = (u64::from(level) << GENERATION_BITS | self.generation) << POSITION_BITS | u64::from(position);
        // SAFETY: the empty structure is valid.
        let mut filter: FWPM_FILTER0 = unsafe { mem::zeroed() };
        filter.displayData.name = name.as_mut_ptr();
        filter.layerKey = layer;
        filter.subLayerKey = self.group;
        filter.weight.r#type = FWP_UINT64;
        filter.weight.Anonymous.uint64 = &mut weight;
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

    pub(super) fn remove(&self, number: u64) -> io::Result<()> {
        self.engine.remove(number)
    }
}

/// The value of a condition, in memory that stays where it is.
pub(super) enum Value {
    App(AppId),
    User { value: Box<FWP_BYTE_BLOB>, _rights: Rights },
    Through(Box<u64>),
    WithinThisPc,
    OutsideNetwork(u32),
    ToIpv4(Box<FWP_V4_ADDR_AND_MASK>),
    ToIpv6(Box<FWP_V6_ADDR_AND_MASK>),
    ToPort(u16),
    FromPort(u16),
    Protocol(u8),
}

impl Value {
    pub(super) fn of(condition: &Condition) -> io::Result<Self> {
        Ok(match condition {
            Condition::App(path) => Self::App(AppId::of(path)?),
            Condition::User(user) => {
                // The condition is true for those who have the right to match the filter (CC).
                let rights = Rights::of(&format!("O:SYG:SYD:(A;;CC;;;{user})"))?;
                let value = FWP_BYTE_BLOB { size: rights.size(), data: rights.descriptor().cast() };
                Self::User { value: Box::new(value), _rights: rights }
            }
            Condition::Through(luid) => Self::Through(Box::new(*luid)),
            Condition::WithinThisPc => Self::WithinThisPc,
            // SAFETY: this only returns a number, the one of the PC's own network.
            Condition::InContainer => Self::OutsideNetwork(unsafe { GetCurrentThreadCompartmentId() }),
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
            Condition::FromPort(port) => Self::FromPort(*port),
            Condition::Protocol(protocol) => Self::Protocol(*protocol),
        })
    }

    /// It points into this value.
    pub(super) fn condition(&self, direction: Direction) -> FWPM_FILTER_CONDITION0 {
        let (adapter, destination) = match direction {
            Direction::Out | Direction::In => (FWPM_CONDITION_IP_LOCAL_INTERFACE, FWPM_CONDITION_IP_REMOTE_ADDRESS),
            Direction::Forwarded => (FWPM_CONDITION_IP_FORWARD_INTERFACE, FWPM_CONDITION_IP_DESTINATION_ADDRESS),
        };
        // SAFETY: the empty value is valid, and each kind gets the member that belongs to it.
        unsafe {
            let mut value: FWP_CONDITION_VALUE0 = mem::zeroed();
            let to = &mut value.Anonymous;
            let (field, matching, kind) = match self {
                Self::App(id) => {
                    to.byteBlob = id.0;
                    (FWPM_CONDITION_ALE_APP_ID, FWP_MATCH_EQUAL, FWP_BYTE_BLOB_TYPE)
                }
                Self::User { value, .. } => {
                    to.sd = (&raw const **value).cast_mut();
                    (FWPM_CONDITION_ALE_USER_ID, FWP_MATCH_EQUAL, FWP_SECURITY_DESCRIPTOR_TYPE)
                }
                Self::Through(luid) => {
                    to.uint64 = (&raw const **luid).cast_mut();
                    (adapter, FWP_MATCH_EQUAL, FWP_UINT64)
                }
                Self::WithinThisPc => {
                    to.uint32 = FWP_CONDITION_FLAG_IS_LOOPBACK;
                    (FWPM_CONDITION_FLAGS, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT32)
                }
                Self::OutsideNetwork(number) => {
                    to.uint32 = *number;
                    (FWPM_CONDITION_COMPARTMENT_ID, FWP_MATCH_NOT_EQUAL, FWP_UINT32)
                }
                Self::ToIpv4(prefix) => {
                    to.v4AddrMask = (&raw const **prefix).cast_mut();
                    (destination, FWP_MATCH_EQUAL, FWP_V4_ADDR_MASK)
                }
                Self::ToIpv6(prefix) => {
                    to.v6AddrMask = (&raw const **prefix).cast_mut();
                    (destination, FWP_MATCH_EQUAL, FWP_V6_ADDR_MASK)
                }
                Self::ToPort(port) => {
                    to.uint16 = *port;
                    (FWPM_CONDITION_IP_REMOTE_PORT, FWP_MATCH_EQUAL, FWP_UINT16)
                }
                Self::FromPort(port) => {
                    to.uint16 = *port;
                    (FWPM_CONDITION_IP_LOCAL_PORT, FWP_MATCH_EQUAL, FWP_UINT16)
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
            check(FwpmEngineOpen0(ptr::null(), RPC_C_AUTHN_DEFAULT as u32, ptr::null(), &session, &mut engine))?;
        }
        Ok(Self(engine))
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0
    }

    fn add(&self, filter: &FWPM_FILTER0) -> io::Result<u64> {
        let mut number = 0;
        // SAFETY: the engine is open, and all that the filter points to is there during the call.
        check(unsafe { FwpmFilterAdd0(self.0, filter, ptr::null_mut(), &mut number) })?;
        Ok(number)
    }

    fn remove(&self, number: u64) -> io::Result<()> {
        // SAFETY: the engine is open.
        ignoring(FILTER_NOT_FOUND, unsafe { FwpmFilterDeleteById0(self.0, number) })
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

    /// Unless some filters are still in it.
    fn remove_group(&self, number: u128) -> io::Result<()> {
        // SAFETY: the engine is open.
        let error = unsafe { FwpmSubLayerDeleteByKey0(self.0, &GUID::from_u128(number)) };
        if error == IN_USE { Ok(()) } else { ignoring(SUBLAYER_NOT_FOUND, error) }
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
        self.0.iter().flat_map(Found::iter).filter(|filter| is_own(filter))
    }
}

pub(super) fn is_own(filter: &FWPM_FILTER0) -> bool {
    is_doormans(number(&filter.subLayerKey))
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
        let by = if is_doormans(*group) { "Doorman" } else { "others" };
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

impl Decided {
    /// The path of the program the way that people have it, but in small letters. None if Windows has no letter for its disk.
    pub fn path(&self) -> Option<String> {
        const NETWORK: &str = r"\device\mup\";
        if let Some(rest) = self.app.strip_prefix(NETWORK) {
            return Some(format!(r"\\{rest}"));
        }
        (b'A'..=b'Z').find_map(|letter| {
            let (drive, mut device) = (format!("{}:", char::from(letter)), [0u16; 512]);
            // SAFETY: the buffer has the stated length, and Windows ends the text with a 0.
            let device = unsafe {
                let length = QueryDosDeviceW(wide(&drive).as_ptr(), device.as_mut_ptr(), device.len() as u32);
                if length == 0 { return None } else { text(device.as_ptr()) }
            };
            let rest = self.app.strip_prefix(&device.to_lowercase()).filter(|rest| rest.starts_with('\\'))?;
            Some(drive + rest)
        })
    }
}

/// The names of a filter's group and of the filter itself, which their program has given them.
pub fn name_of(filter: u64) -> io::Result<String> {
    let engine = Engine::open(0)?;
    // SAFETY: Windows hands over both structures, with texts that end with a 0, and takes them back once.
    unsafe {
        let mut found: *mut FWPM_FILTER0 = ptr::null_mut();
        check(FwpmFilterGetById0(engine.0, filter, &mut found))?;
        let mut group: *mut FWPM_SUBLAYER0 = ptr::null_mut();
        let result = check(FwpmSubLayerGetByKey0(engine.0, &(*found).subLayerKey, &mut group));
        let names =
            result.map(|()| format!("{}: {}", text((*group).displayData.name), text((*found).displayData.name)));
        FwpmFreeMemory0((&raw mut group).cast());
        FwpmFreeMemory0((&raw mut found).cast());
        names
    }
}

type Report = dyn Fn(Decided) + Send + Sync;

/// Tells about new connections as long as this value is there.
pub struct Watch {
    engine: Engine,
    events: HANDLE,
    report: *mut Box<Report>,
}

impl Watch {
    /// Tells what gets blocked, and also what is allowed if somebody wants to know that.
    pub fn new(with_allowed: bool, report: impl Fn(Decided) + Send + Sync + 'static) -> io::Result<Self> {
        let engine = Engine::open(0)?;
        let report: Box<Report> = Box::new(report);
        let mut watch = Self { engine, events: ptr::null_mut(), report: Box::into_raw(Box::new(report)) };
        // SAFETY: the empty structures are valid, and the report lives until the events have ended.
        unsafe {
            let mut value: FWP_VALUE0 = mem::zeroed();
            value.r#type = FWP_UINT32;
            value.Anonymous.uint32 = 1;
            check(FwpmEngineSetOption0(watch.engine.0, FWPM_ENGINE_COLLECT_NET_EVENTS, &value))?;
            if with_allowed {
                value.Anonymous.uint32 = FWPM_NET_EVENT_KEYWORD_CLASSIFY_ALLOW;
                check(FwpmEngineSetOption0(watch.engine.0, FWPM_ENGINE_NET_EVENT_MATCH_ANY_KEYWORDS, &value))?;
            }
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
