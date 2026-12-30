//! Copies the filters of others for the connections through Doorman's adapter. See `others`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::fmt;
use std::io;
use std::mem;
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_CALLOUT_TERMINATING, FWP_ACTION_CALLOUT_UNKNOWN, FWP_ACTION_PERMIT, FWP_BYTE_ARRAY16,
    FWP_BYTE_ARRAY16_TYPE, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_FLAG_IS_LOOPBACK, FWP_CONDITION_VALUE0,
    FWP_DATA_TYPE, FWP_FILTER_ENUM_OVERLAPPING, FWP_MATCH_EQUAL, FWP_MATCH_FLAGS_ALL_SET, FWP_MATCH_FLAGS_ANY_SET,
    FWP_MATCH_NOT_EQUAL, FWP_MATCH_RANGE, FWP_RANGE_TYPE, FWP_RANGE0, FWP_SECURITY_DESCRIPTOR_TYPE, FWP_SID, FWP_UINT8,
    FWP_UINT16, FWP_UINT32, FWP_UINT64, FWP_V4_ADDR_AND_MASK, FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK,
    FWP_VALUE0, FWPM_CONDITION_CURRENT_PROFILE_ID, FWPM_CONDITION_FLAGS, FWPM_CONDITION_INTERFACE_INDEX,
    FWPM_CONDITION_INTERFACE_TYPE, FWPM_CONDITION_IP_LOCAL_ADDRESS, FWPM_CONDITION_IP_LOCAL_INTERFACE,
    FWPM_CONDITION_IP_NEXTHOP_INTERFACE, FWPM_CONDITION_LOCAL_INTERFACE_PROFILE_ID,
    FWPM_CONDITION_NEXTHOP_INTERFACE_INDEX, FWPM_CONDITION_NEXTHOP_INTERFACE_PROFILE_ID,
    FWPM_CONDITION_NEXTHOP_INTERFACE_TYPE, FWPM_CONDITION_NEXTHOP_SUB_INTERFACE_INDEX,
    FWPM_CONDITION_NEXTHOP_TUNNEL_TYPE, FWPM_CONDITION_ORIGINAL_PROFILE_ID, FWPM_CONDITION_SUB_INTERFACE_INDEX,
    FWPM_CONDITION_TUNNEL_TYPE, FWPM_FILTER_CHANGE0, FWPM_FILTER_CONDITION0, FWPM_FILTER_ENUM_TEMPLATE0,
    FWPM_FILTER_FLAG_BOOTTIME, FWPM_FILTER_FLAG_DISABLED, FWPM_FILTER_SUBSCRIPTION0, FWPM_FILTER0,
    FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_PROVIDER_MPSSVC_APP_ISOLATION,
    FWPM_PROVIDER_MPSSVC_WF, FWPM_PROVIDER_MPSSVC_WSH, FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_ADD,
    FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_DELETE, FwpmFilterSubscribeChanges0, FwpmFilterUnsubscribeChanges0,
};
use windows_sys::Win32::Security::GetLengthSid;
use windows_sys::core::GUID;

use super::filter::{Condition, Direction, Engine, Filters, Found, Value, Verdict, is_own, number};
use super::{check, text};
use crate::others::{self, Combined, Exit, Property, Question, Rule, Values, combine, counts};

const LAYERS: [GUID; 2] = [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6];
/// Of Windows' own firewall. What code it has in the filter only looks, such as at FTP.
const OF_WINDOWS: [GUID; 3] = [FWPM_PROVIDER_MPSSVC_WF, FWPM_PROVIDER_MPSSVC_WSH, FWPM_PROVIDER_MPSSVC_APP_ISOLATION];

/// The filters of others for new connections.
pub struct Others {
    /// For IPv4 and IPv6.
    found: [Found; 2],
    /// The weight of each group.
    places: HashMap<u128, u16>,
}

impl Others {
    pub fn read() -> io::Result<Self> {
        let engine = Engine::open(0)?;
        Ok(Self { found: [engine.filters(LAYERS[0])?, engine.filters(LAYERS[1])?], places: engine.groups()? })
    }

    fn iter(&self, family: usize) -> impl Iterator<Item = &FWPM_FILTER0> {
        const OFF: u32 = FWPM_FILTER_FLAG_DISABLED | FWPM_FILTER_FLAG_BOOTTIME;
        self.found[family].iter().filter(|filter| filter.flags & OFF == 0 && !is_own(filter))
    }

    /// What they say about connections that would leave over these exits.
    pub fn rules(&self, exits: &[Vec<Exit>; 2]) -> Rules<'_> {
        let code = self.iter(0).chain(self.iter(1)).find(|filter| is_foreign_code(filter));
        Rules { lists: [0, 1].map(|family| self.list(family, &exits[family])), code: code.map(name) }
    }

    fn list(&self, family: usize, exits: &[Exit]) -> Combined<&FWPM_FILTER_CONDITION0> {
        let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for filter in self.iter(family) {
            let group = number(&filter.subLayerKey);
            let place = self.places.get(&group).copied().unwrap_or_default();
            // SAFETY: Windows always tells the weight that a filter has got, as a number.
            let weight = unsafe { *filter.effectiveWeight.Anonymous.uint64 };
            let rules = groups.entry((Reverse(place), group)).or_default();
            rules.extend(rule(filter, exits).map(|rule| (Reverse(weight), rule)));
        }
        combine(groups.into_values().map(in_order).collect())
    }
}

/// The highest weight first. Windows makes no promise about two with the same weight, so the strict one comes first there. The
/// rest of the order only makes sure that the same rules always lead to the same list.
fn in_order<T: Clone>(mut rules: Vec<(Reverse<u64>, Rule<T>)>) -> Vec<Rule<T>> {
    rules.sort_by_cached_key(|(weight, rule)| (*weight, !rule.blocks, rule.outline()));
    rules.into_iter().map(|(_, rule)| rule).collect()
}

/// For IPv4 and IPv6.
pub struct Rules<'a> {
    lists: [Combined<&'a FWPM_FILTER_CONDITION0>; 2],
    /// The name of a filter that runs code of another program. Nobody can tell what that would say.
    code: Option<String>,
}

impl Rules<'_> {
    /// If Doorman doesn't know all that others block, they have to keep the last word themselves.
    pub fn are_complete(&self) -> bool {
        self.code.is_none() && self.lists.iter().all(|list| list.is_exact)
    }

    /// Each with its family: 0 is IPv4, and 1 is IPv6.
    fn always_blocked(&self) -> impl Iterator<Item = (usize, &Rule<&FWPM_FILTER_CONDITION0>)> {
        self.lists
            .iter()
            .enumerate()
            .flat_map(|(family, list)| list.always_blocked.iter().map(move |rule| (family, rule)))
    }
}

impl fmt::Display for Rules<'_> {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let lists: usize = self.lists.iter().map(|list| list.rules.len()).sum();
        write!(to, "{} always block, and {lists} have exceptions", self.always_blocked().count())?;
        match &self.code {
            Some(name) => write!(to, ", and code of another program: {name}"),
            None if !self.are_complete() => write!(to, ", and some that Doorman can’t combine"),
            None => Ok(()),
        }
    }
}

/// Doorman's filters for the rules of others. They are only for the connections through its adapter.
pub struct Copies {
    pub group: u128,
    level: u8,
    adapter: u64,
    /// The numbers of these filters. They can come and go one by one, because each of them only blocks.
    always_blocked: HashMap<(usize, Rule<()>), u64>,
    filters: Filters,
    list: Option<List>,
}

/// These filters only change together.
struct List {
    /// What they were made from.
    rules: [Vec<Rule<()>>; 2],
    are_complete: bool,
    filters: Filters,
}

impl Copies {
    /// The next level above has to be free, too.
    pub fn new(group: u128, level: u8, adapter: u64) -> io::Result<Self> {
        let filters = Filters::of_doorman(group, None)?;
        Ok(Self { group, level, adapter, always_blocked: HashMap::new(), filters, list: None })
    }

    /// In this order, nothing gets through in between that the rules block before and after. Returns whether anything has
    /// changed.
    pub fn update(&mut self, rules: &Rules) -> io::Result<bool> {
        let mut has_changed = false;
        let mut wanted = HashSet::new();
        for (family, rule) in rules.always_blocked() {
            let key = (family, rule.outline());
            if !self.always_blocked.contains_key(&key) {
                let number = self.add(&self.filters, rule, Verdict::Block, (self.level + 1, 0), family)?;
                self.always_blocked.insert(key.clone(), number);
                has_changed = true;
            }
            wanted.insert(key);
        }
        has_changed |= self.update_list(rules)?;
        for (_, number) in self.always_blocked.extract_if(|key, _| !wanted.contains(key)) {
            self.filters.remove(number)?;
            has_changed = true;
        }
        Ok(has_changed)
    }

    fn update_list(&mut self, new: &Rules) -> io::Result<bool> {
        let rules = new.lists.each_ref().map(|list| list.rules.iter().map(Rule::outline).collect::<Vec<_>>());
        let are_complete = new.are_complete();
        if self.list.as_ref().is_some_and(|list| list.rules == rules && list.are_complete == are_complete) {
            return Ok(false);
        }
        let permit = if are_complete { Verdict::PermitForGood } else { Verdict::Permit };
        let filters = Filters::of_doorman(self.group, self.list.as_ref().map(|list| &list.filters))?;
        for (family, list) in new.lists.iter().enumerate() {
            for (rule, position) in list.rules.iter().rev().zip(0..) {
                let verdict = if rule.blocks { Verdict::Block } else { permit };
                self.add(&filters, rule, verdict, (self.level, position), family)?;
            }
        }
        self.list = Some(List { rules, are_complete, filters }); // the ones before go now, all at once
        Ok(true)
    }

    fn add(
        &self,
        filters: &Filters,
        rule: &Rule<&FWPM_FILTER_CONDITION0>,
        verdict: Verdict,
        place: (u8, u32),
        family: usize,
    ) -> io::Result<u64> {
        let through_adapter = Value::of(&Condition::Through(self.adapter))?;
        let narrowed: Vec<_> = rule.conditions.iter().map(Narrowed::of).collect();
        let conditions = rule.conditions.iter().zip(&narrowed);
        let conditions = conditions.map(|(it, part)| part.as_ref().map_or(*it.original, |it| it.condition()));
        let mut conditions: Vec<_> = conditions.chain([through_adapter.condition(Direction::Out)]).collect();
        let name = if rule.blocks { &rule.name } else { "Doorman" };
        filters.add_with(name, verdict, place, LAYERS[family], 0, &mut conditions)
    }
}

/// What a filter says about connections that would leave over these exits, if it says anything.
fn rule<'a>(filter: &'a FWPM_FILTER0, exits: &[Exit]) -> Option<Rule<&'a FWPM_FILTER_CONDITION0>> {
    let (blocks, conditions) = (blocks(filter), conditions(filter));
    let questions: Vec<_> = conditions.iter().filter_map(question).collect();
    if !blocks && filter.action.r#type != FWP_ACTION_PERMIT
        || conditions.iter().any(is_within_this_pc)
        || !counts(blocks, &questions, exits)
    {
        return None;
    }
    let others = conditions.iter().filter(|condition| question(condition).is_none());
    let conditions = others.map(|original| others::Condition {
        field: number(&original.fieldKey),
        values: values(original),
        original,
    });
    Some(Rule { name: name(filter), blocks, conditions: conditions.collect() })
}

fn blocks(filter: &FWPM_FILTER0) -> bool {
    filter.action.r#type == FWP_ACTION_BLOCK
}

/// Connections through an adapter never are.
fn is_within_this_pc(condition: &FWPM_FILTER_CONDITION0) -> bool {
    // SAFETY: flags are always a number of 32 bits.
    let flags = || unsafe { condition.conditionValue.Anonymous.uint32 };
    number(&condition.fieldKey) == number(&FWPM_CONDITION_FLAGS)
        && match condition.matchType {
            FWP_MATCH_FLAGS_ALL_SET => flags() & FWP_CONDITION_FLAG_IS_LOOPBACK != 0,
            FWP_MATCH_FLAGS_ANY_SET => flags() == FWP_CONDITION_FLAG_IS_LOOPBACK,
            _ => false,
        }
}

/// Code in the filter that can block a connection. What Windows' own firewall has there only looks, such as at FTP.
fn is_foreign_code(filter: &FWPM_FILTER0) -> bool {
    // SAFETY: the provider is there as long as the filter.
    let by = unsafe { filter.providerKey.as_ref() }.map(number);
    [FWP_ACTION_CALLOUT_TERMINATING, FWP_ACTION_CALLOUT_UNKNOWN].contains(&filter.action.r#type)
        && !OF_WINDOWS.iter().any(|provider| Some(number(provider)) == by)
}

fn name(filter: &FWPM_FILTER0) -> String {
    // SAFETY: the name ends with a 0, and stays as long as the filter.
    unsafe { text(filter.displayData.name) }
}

/// The values for which a condition holds.
fn values(condition: &FWPM_FILTER_CONDITION0) -> Values {
    let value = &condition.conditionValue;
    let only = |number: u128| Values::Range(number, number);
    // SAFETY: the type says which member it is, and what it points to stays as long as the filter.
    unsafe {
        let of = &value.Anonymous;
        match (condition.matchType, value.r#type) {
            (FWP_MATCH_EQUAL, FWP_UINT8) => only(of.uint8.into()),
            (FWP_MATCH_EQUAL, FWP_UINT16) => only(of.uint16.into()),
            (FWP_MATCH_EQUAL, FWP_UINT32) => only(of.uint32.into()),
            (FWP_MATCH_EQUAL, FWP_BYTE_ARRAY16_TYPE) => only(u128::from_be_bytes((*of.byteArray16).byteArray16)),
            (FWP_MATCH_EQUAL, FWP_V4_ADDR_MASK) if is_prefix((*of.v4AddrMask).mask) => {
                let FWP_V4_ADDR_AND_MASK { addr, mask } = *of.v4AddrMask;
                Values::Range((addr & mask).into(), (addr | !mask).into())
            }
            (FWP_MATCH_EQUAL, FWP_V6_ADDR_MASK) => {
                let FWP_V6_ADDR_AND_MASK { addr, prefixLength } = *of.v6AddrMask;
                let (address, rest) =
                    (u128::from_be_bytes(addr), u128::MAX.checked_shr(prefixLength.into()).unwrap_or(0));
                Values::Range(address & !rest, address | rest)
            }
            (FWP_MATCH_RANGE, FWP_RANGE_TYPE) => {
                let FWP_RANGE0 { valueLow, valueHigh } = &*of.rangeValue;
                match (number_of(valueLow), number_of(valueHigh)) {
                    (Some(from), Some(to)) => Values::Range(from, to),
                    _ => Values::Unclear(bytes_of(condition)),
                }
            }
            (FWP_MATCH_EQUAL, FWP_BYTE_BLOB_TYPE) => Values::One(bytes_of(condition)),
            _ => Values::Unclear(bytes_of(condition)),
        }
    }
}

fn is_prefix(mask: u32) -> bool {
    mask.leading_ones() + mask.trailing_zeros() == 32
}

/// The end of a range.
unsafe fn number_of(value: &FWP_VALUE0) -> Option<u128> {
    // SAFETY: the caller makes sure that what it points to is there. The type says which member it is.
    unsafe {
        match value.r#type {
            FWP_UINT8 => Some(value.Anonymous.uint8.into()),
            FWP_UINT16 => Some(value.Anonymous.uint16.into()),
            FWP_UINT32 => Some(value.Anonymous.uint32.into()),
            FWP_BYTE_ARRAY16_TYPE => Some(u128::from_be_bytes((*value.Anonymous.byteArray16).byteArray16)),
            _ => None,
        }
    }
}

/// The same for the same condition.
fn bytes_of(condition: &FWPM_FILTER_CONDITION0) -> Vec<u8> {
    let value = &condition.conditionValue;
    // SAFETY: the type says which member it is, and what it points to stays as long as the filter.
    let bytes = unsafe {
        match value.r#type {
            FWP_BYTE_BLOB_TYPE | FWP_SECURITY_DESCRIPTOR_TYPE => {
                let FWP_BYTE_BLOB { size, data } = *value.Anonymous.byteBlob;
                slice::from_raw_parts(data, size as usize)
            }
            FWP_SID => {
                let sid = value.Anonymous.sid.cast_const();
                slice::from_raw_parts(sid.cast(), GetLengthSid(sid.cast_mut().cast()) as usize)
            }
            FWP_UINT8 => slice::from_ref(&value.Anonymous.uint8),
            FWP_UINT16 => &value.Anonymous.uint16.to_ne_bytes(),
            FWP_UINT32 => &value.Anonymous.uint32.to_ne_bytes(),
            // Where something is. The same place holds the same.
            _ => slice::from_raw_parts((&raw const value.Anonymous).cast(), mem::size_of_val(&value.Anonymous)),
        }
    };
    [&condition.matchType.to_ne_bytes(), bytes].concat()
}

/// A range that is only a part of what a condition has, in memory that stays where it is.
struct Narrowed(Box<(FWP_RANGE0, [FWP_BYTE_ARRAY16; 2])>, GUID);

impl Narrowed {
    fn of(condition: &others::Condition<&FWPM_FILTER_CONDITION0>) -> Option<Self> {
        let Values::Range(from, to) = condition.values else { return None };
        if values(condition.original) == condition.values {
            return None;
        }
        let ends = [from, to].map(|end| FWP_BYTE_ARRAY16 { byteArray16: end.to_be_bytes() });
        // SAFETY: the empty range is valid.
        let mut part = Box::new((unsafe { mem::zeroed::<FWP_RANGE0>() }, ends));
        let kind = kind_of_number(&condition.original.conditionValue);
        let (range, ends) = &mut *part;
        for ((to, end), bytes) in [&mut range.valueLow, &mut range.valueHigh].into_iter().zip([from, to]).zip(ends) {
            to.r#type = kind;
            match kind {
                FWP_UINT8 => to.Anonymous.uint8 = end as u8,
                FWP_UINT16 => to.Anonymous.uint16 = end as u16,
                FWP_UINT32 => to.Anonymous.uint32 = end as u32,
                _ => to.Anonymous.byteArray16 = bytes,
            }
        }
        Some(Self(part, condition.original.fieldKey))
    }

    /// It points into this value.
    fn condition(&self) -> FWPM_FILTER_CONDITION0 {
        // SAFETY: the empty value is valid.
        let mut value: FWP_CONDITION_VALUE0 = unsafe { mem::zeroed() };
        value.r#type = FWP_RANGE_TYPE;
        value.Anonymous.rangeValue = (&raw const self.0.0).cast_mut();
        FWPM_FILTER_CONDITION0 { fieldKey: self.1, matchType: FWP_MATCH_RANGE, conditionValue: value }
    }
}

/// How Windows writes the numbers of a field.
fn kind_of_number(value: &FWP_CONDITION_VALUE0) -> FWP_DATA_TYPE {
    match value.r#type {
        FWP_V4_ADDR_MASK => FWP_UINT32,
        FWP_V6_ADDR_MASK => FWP_BYTE_ARRAY16_TYPE,
        // SAFETY: the range stays as long as the filter.
        FWP_RANGE_TYPE => unsafe { (*value.Anonymous.rangeValue).valueLow.r#type },
        kind => kind,
    }
}

fn conditions(filter: &FWPM_FILTER0) -> &[FWPM_FILTER_CONDITION0] {
    if filter.numFilterConditions == 0 {
        return &[];
    }
    // SAFETY: there are so many, and they stay as long as the filter.
    unsafe { slice::from_raw_parts(filter.filterCondition, filter.numFilterConditions as usize) }
}

/// What a condition asks about the adapter. None if it is about something else, and `Some(None)` if Doorman can't tell.
fn question(condition: &FWPM_FILTER_CONDITION0) -> Option<Option<Question>> {
    const PROPERTIES: [(GUID, Option<Property>); 15] = [
        (FWPM_CONDITION_IP_LOCAL_INTERFACE, Some(Property::Luid)),
        (FWPM_CONDITION_IP_NEXTHOP_INTERFACE, Some(Property::Luid)),
        (FWPM_CONDITION_INTERFACE_INDEX, Some(Property::Index)),
        (FWPM_CONDITION_NEXTHOP_INTERFACE_INDEX, Some(Property::Index)),
        (FWPM_CONDITION_INTERFACE_TYPE, Some(Property::Kind)),
        (FWPM_CONDITION_NEXTHOP_INTERFACE_TYPE, Some(Property::Kind)),
        (FWPM_CONDITION_TUNNEL_TYPE, Some(Property::Tunnel)),
        (FWPM_CONDITION_NEXTHOP_TUNNEL_TYPE, Some(Property::Tunnel)),
        (FWPM_CONDITION_ORIGINAL_PROFILE_ID, Some(Property::Profile)),
        (FWPM_CONDITION_CURRENT_PROFILE_ID, Some(Property::Profile)),
        (FWPM_CONDITION_LOCAL_INTERFACE_PROFILE_ID, Some(Property::Profile)),
        (FWPM_CONDITION_NEXTHOP_INTERFACE_PROFILE_ID, Some(Property::Profile)),
        (FWPM_CONDITION_IP_LOCAL_ADDRESS, None),
        (FWPM_CONDITION_SUB_INTERFACE_INDEX, None),
        (FWPM_CONDITION_NEXTHOP_SUB_INTERFACE_INDEX, None),
    ];
    let field = number(&condition.fieldKey);
    let (_, property) = PROPERTIES.iter().find(|(key, _)| number(key) == field)?;
    let value = &condition.conditionValue;
    // SAFETY: the type says which member it is, and what it points to stays as long as the filter.
    let expected = unsafe {
        match value.r#type {
            FWP_UINT32 => Some(u64::from(value.Anonymous.uint32)),
            FWP_UINT64 => value.Anonymous.uint64.as_ref().copied(),
            _ => None,
        }
    };
    let is_negated = match condition.matchType {
        FWP_MATCH_EQUAL => Some(false),
        FWP_MATCH_NOT_EQUAL => Some(true),
        _ => None,
    };
    let known = property.zip(expected).zip(is_negated);
    Some(known.map(|((property, expected), is_negated)| Question { field, property, expected, is_negated }))
}

type Tell = dyn Fn() + Send + Sync;

/// Tells each time that somebody changes a filter for new connections, as long as this value is there. Doorman does so too.
pub struct ChangeWatch {
    engine: Engine,
    subscriptions: [HANDLE; 2],
    tell: *mut Box<Tell>,
}

impl ChangeWatch {
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let tell: Box<Tell> = Box::new(tell);
        let tell = Box::into_raw(Box::new(tell));
        let mut watch = Self { engine: Engine::open(0)?, subscriptions: [ptr::null_mut(); 2], tell };
        for (layer, subscription) in LAYERS.into_iter().zip(&mut watch.subscriptions) {
            // SAFETY: the empty structures are valid, and `tell` lives until the subscriptions have ended.
            unsafe {
                let mut template: FWPM_FILTER_ENUM_TEMPLATE0 = mem::zeroed();
                template.layerKey = layer;
                template.enumType = FWP_FILTER_ENUM_OVERLAPPING;
                template.actionMask = u32::MAX;
                let mut wanted: FWPM_FILTER_SUBSCRIPTION0 = mem::zeroed();
                wanted.enumTemplate = &mut template;
                wanted.flags = FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_ADD | FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_DELETE;
                let engine = watch.engine.handle();
                check(FwpmFilterSubscribeChanges0(engine, &wanted, Some(on_change), tell.cast(), subscription))?;
            }
        }
        Ok(watch)
    }
}

impl Drop for ChangeWatch {
    fn drop(&mut self) {
        // SAFETY: after these calls, Windows uses `tell` no more.
        unsafe {
            for subscription in self.subscriptions.into_iter().filter(|it| !it.is_null()) {
                FwpmFilterUnsubscribeChanges0(self.engine.handle(), subscription);
            }
            drop(Box::from_raw(self.tell));
        }
    }
}

unsafe extern "system" fn on_change(tell: *mut c_void, _: *const FWPM_FILTER_CHANGE0) {
    // SAFETY: Windows hands over what the subscription has given it.
    unsafe { (*tell.cast::<Box<Tell>>())() };
}
