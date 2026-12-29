//! Copies the filters of others for the connections through Doorman's adapter. See `others`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::io;
use std::mem;
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_CALLOUT_TERMINATING, FWP_ACTION_CALLOUT_UNKNOWN, FWP_ACTION_PERMIT,
    FWP_FILTER_ENUM_OVERLAPPING, FWP_MATCH_EQUAL, FWP_MATCH_NOT_EQUAL, FWP_UINT32, FWP_UINT64,
    FWPM_CONDITION_CURRENT_PROFILE_ID, FWPM_CONDITION_INTERFACE_INDEX, FWPM_CONDITION_INTERFACE_TYPE,
    FWPM_CONDITION_IP_LOCAL_ADDRESS, FWPM_CONDITION_IP_LOCAL_INTERFACE, FWPM_CONDITION_IP_NEXTHOP_INTERFACE,
    FWPM_CONDITION_LOCAL_INTERFACE_PROFILE_ID, FWPM_CONDITION_NEXTHOP_INTERFACE_INDEX,
    FWPM_CONDITION_NEXTHOP_INTERFACE_PROFILE_ID, FWPM_CONDITION_NEXTHOP_INTERFACE_TYPE,
    FWPM_CONDITION_NEXTHOP_SUB_INTERFACE_INDEX, FWPM_CONDITION_NEXTHOP_TUNNEL_TYPE, FWPM_CONDITION_ORIGINAL_PROFILE_ID,
    FWPM_CONDITION_SUB_INTERFACE_INDEX, FWPM_CONDITION_TUNNEL_TYPE, FWPM_FILTER_CHANGE0, FWPM_FILTER_CONDITION0,
    FWPM_FILTER_ENUM_TEMPLATE0, FWPM_FILTER_FLAG_BOOTTIME, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT,
    FWPM_FILTER_FLAG_DISABLED, FWPM_FILTER_FLAG_INDEXED, FWPM_FILTER_SUBSCRIPTION0, FWPM_FILTER0,
    FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_PROVIDER_MPSSVC_APP_ISOLATION,
    FWPM_PROVIDER_MPSSVC_WF, FWPM_PROVIDER_MPSSVC_WSH, FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_ADD,
    FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_DELETE, FwpmFilterSubscribeChanges0, FwpmFilterUnsubscribeChanges0,
};
use windows_sys::core::GUID;

use super::check;
use super::filter::{Condition, Engine, Filters, Found, Place, Value, is_own, number};
use crate::others::{Exit, Property, Question, counts};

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

    /// Each with its family: 0 is IPv4, and 1 is IPv6.
    fn iter(&self) -> impl Iterator<Item = (usize, &FWPM_FILTER0)> {
        const OFF: u32 = FWPM_FILTER_FLAG_DISABLED | FWPM_FILTER_FLAG_BOOTTIME;
        let all = |family: usize| self.found[family].iter().map(move |filter| (family, filter));
        let all = all(0).chain(all(1));
        all.filter(|(_, filter)| filter.flags & OFF == 0 && !is_own(number(&filter.subLayerKey)))
    }

    /// The numbers of all filters. Windows gives a new one to each, also if somebody only changes it.
    pub fn numbers(&self) -> Vec<u64> {
        self.iter().map(|(_, filter)| filter.filterId).collect()
    }

    /// Whether copies can do all that they do. Another program can also have code of its own in the filter.
    pub fn can_be_copied(&self) -> bool {
        let mut code = self.iter().filter(|(_, filter)| {
            // SAFETY: the provider is there as long as the filter.
            let by = unsafe { filter.providerKey.as_ref() }.map(number);
            let is_of_windows = OF_WINDOWS.iter().any(|provider| Some(number(provider)) == by);
            [FWP_ACTION_CALLOUT_TERMINATING, FWP_ACTION_CALLOUT_UNKNOWN].contains(&filter.action.r#type)
                && !is_of_windows
        });
        code.next().is_none() && self.blocking_groups().count() <= Place::COPIES
    }

    /// Those that can block something, the first one first.
    fn blocking_groups(&self) -> impl Iterator<Item = Vec<(usize, &FWPM_FILTER0)>> {
        let mut groups: BTreeMap<Reverse<u16>, Vec<_>> = BTreeMap::new();
        for (family, filter) in self.iter() {
            let place = self.places.get(&number(&filter.subLayerKey)).copied().unwrap_or_default();
            groups.entry(Reverse(place)).or_default().push((family, filter));
        }
        groups.into_values().filter(|group| group.iter().any(|(_, filter)| blocks(filter)))
    }

    /// Everybody else decides about connections through this adapter as if they left over these exits.
    pub fn copy(&self, filters: &mut Filters, adapter: u64, exits: &[Vec<Exit>; 2]) -> io::Result<()> {
        let through_adapter = Value::of(&Condition::Through(adapter))?;
        for (place, group) in self.blocking_groups().take(Place::COPIES).enumerate() {
            filters.go_to(Place::Copy(place));
            for (family, filter) in group {
                let questions: Vec<_> = conditions(filter).iter().filter_map(question).collect();
                let decides = blocks(filter) || filter.action.r#type == FWP_ACTION_PERMIT;
                if decides && counts(blocks(filter), &questions, &exits[family]) {
                    let others = conditions(filter).iter().filter(|condition| question(condition).is_none());
                    let mut conditions: Vec<_> = others.copied().chain([through_adapter.condition()]).collect();
                    filters.engine.add(&copy_of(filter, filters.group, &mut conditions))?;
                }
            }
        }
        Ok(())
    }
}

fn blocks(filter: &FWPM_FILTER0) -> bool {
    filter.action.r#type == FWP_ACTION_BLOCK
}

/// The same for Doorman's group, with these conditions.
fn copy_of(filter: &FWPM_FILTER0, group: GUID, conditions: &mut [FWPM_FILTER_CONDITION0]) -> FWPM_FILTER0 {
    // SAFETY: the empty structure is valid.
    let mut copy: FWPM_FILTER0 = unsafe { mem::zeroed() };
    copy.displayData.name = filter.displayData.name;
    copy.layerKey = filter.layerKey;
    copy.subLayerKey = group;
    copy.weight = filter.effectiveWeight;
    copy.flags = filter.flags & (FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT | FWPM_FILTER_FLAG_INDEXED);
    copy.action.r#type = filter.action.r#type;
    copy.numFilterConditions = conditions.len() as u32;
    copy.filterCondition = conditions.as_mut_ptr();
    copy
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
    Some(known.map(|((property, expected), is_negated)| Question { property, expected, is_negated }))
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
