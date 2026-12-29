//! Temporary: all filters for new connections over IPv4, with everything that they ask.
use std::collections::HashMap;
use std::{mem, ptr, slice};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW};
use windows_sys::core::GUID;

fn number(id: &GUID) -> u128 {
    let first = u128::from(id.data1) << 96 | u128::from(id.data2) << 80 | u128::from(id.data3) << 64;
    first | u128::from(u64::from_be_bytes(id.data4))
}

unsafe fn text(text: *const u16) -> String {
    unsafe {
        if text.is_null() { return String::new(); }
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}

macro_rules! fields { ($($name:ident)*) => { [$((number(&$name), stringify!($name))),*] } }

unsafe fn value(value: &FWP_CONDITION_VALUE0) -> String {
    unsafe {
        let of = &value.Anonymous;
        match value.r#type {
            FWP_UINT8 => of.uint8.to_string(),
            FWP_UINT16 => of.uint16.to_string(),
            FWP_UINT32 => format!("{:#x}", of.uint32),
            FWP_UINT64 => format!("{:#x}", *of.uint64),
            FWP_BYTE_BLOB_TYPE => {
                let blob = &*of.byteBlob;
                text(blob.data.cast()).rsplit('\\').next().unwrap().to_string()
            }
            FWP_SECURITY_DESCRIPTOR_TYPE => {
                let (mut out, mut length) = (ptr::null_mut(), 0);
                ConvertSecurityDescriptorToStringSecurityDescriptorW((*of.sd).data.cast(), 1, 7, &mut out, &mut length);
                text(out)
            }
            FWP_SID => {
                let mut out = ptr::null_mut();
                ConvertSidToStringSidW(of.sid.cast(), &mut out);
                text(out)
            }
            FWP_V4_ADDR_MASK => {
                let it = &*of.v4AddrMask;
                format!("{}/{}", std::net::Ipv4Addr::from(it.addr), it.mask.count_ones())
            }
            FWP_RANGE_TYPE => {
                let range = &*of.rangeValue;
                format!("{:#x}-{:#x} (type {})", range.valueLow.Anonymous.uint32, range.valueHigh.Anonymous.uint32, range.valueLow.r#type)
            }
            other => format!("type {other}"),
        }
    }
}

fn main() {
    let fields = fields![
        FWPM_CONDITION_ALE_APP_ID FWPM_CONDITION_ALE_USER_ID FWPM_CONDITION_ALE_PACKAGE_ID FWPM_CONDITION_IP_PROTOCOL
        FWPM_CONDITION_IP_REMOTE_ADDRESS FWPM_CONDITION_IP_REMOTE_PORT FWPM_CONDITION_IP_LOCAL_PORT FWPM_CONDITION_FLAGS
        FWPM_CONDITION_IP_LOCAL_ADDRESS FWPM_CONDITION_IP_LOCAL_ADDRESS_TYPE FWPM_CONDITION_IP_DESTINATION_ADDRESS_TYPE
        FWPM_CONDITION_ORIGINAL_PROFILE_ID FWPM_CONDITION_CURRENT_PROFILE_ID FWPM_CONDITION_NEXTHOP_TUNNEL_TYPE
        FWPM_CONDITION_NEXTHOP_INTERFACE_TYPE FWPM_CONDITION_ARRIVAL_TUNNEL_TYPE FWPM_CONDITION_ARRIVAL_INTERFACE_TYPE
        FWPM_CONDITION_IP_LOCAL_INTERFACE FWPM_CONDITION_IP_NEXTHOP_INTERFACE FWPM_CONDITION_ALE_ORIGINAL_APP_ID
        FWPM_CONDITION_COMPARTMENT_ID FWPM_CONDITION_ALE_REAUTH_REASON FWPM_CONDITION_ALE_SECURITY_ATTRIBUTE_FQBN_VALUE
    ];
    let fields: HashMap<u128, &str> = fields.into_iter().collect();
    let matches = ["=", ">", "<", ">=", "<=", "in", "all", "any", "none", "=~", "!=", "prefix", "!prefix"];
    unsafe {
        let mut engine: HANDLE = ptr::null_mut();
        let session: FWPM_SESSION0 = mem::zeroed();
        assert_eq!(FwpmEngineOpen0(ptr::null(), 10, ptr::null(), &session, &mut engine), 0);
        let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut::<*mut FWPM_SUBLAYER0>(), 0);
        assert_eq!(FwpmSubLayerCreateEnumHandle0(engine, ptr::null(), &mut search), 0);
        assert_eq!(FwpmSubLayerEnum0(engine, search, u32::MAX, &mut found, &mut count), 0);
        let groups: HashMap<u128, u16> =
            (0..count as usize).map(|at| (number(&(**found.add(at)).subLayerKey), (**found.add(at)).weight)).collect();
        let mut template: FWPM_FILTER_ENUM_TEMPLATE0 = mem::zeroed();
        template.layerKey = FWPM_LAYER_ALE_AUTH_CONNECT_V4;
        template.enumType = FWP_FILTER_ENUM_OVERLAPPING;
        template.flags = FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED;
        template.actionMask = u32::MAX;
        let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut::<*mut FWPM_FILTER0>(), 0);
        assert_eq!(FwpmFilterCreateEnumHandle0(engine, &template, &mut search), 0);
        assert_eq!(FwpmFilterEnum0(engine, search, u32::MAX, &mut found, &mut count), 0);
        let mut lines = Vec::new();
        for at in 0..count as usize {
            let filter = &**found.add(at);
            let group = groups[&number(&filter.subLayerKey)];
            let weight = *filter.effectiveWeight.Anonymous.uint64;
            let action = match filter.action.r#type {
                FWP_ACTION_BLOCK => "BLOCK".to_string(),
                FWP_ACTION_PERMIT => "permit".to_string(),
                other => format!("callout {other:#x}"),
            };
            let conditions: Vec<String> = if filter.numFilterConditions == 0 { vec![] } else {
                slice::from_raw_parts(filter.filterCondition, filter.numFilterConditions as usize).iter().map(|it| {
                    let field = number(&it.fieldKey);
                    let name = fields.get(&field).map_or(format!("{field:032x}"), |name| name["FWPM_CONDITION_".len()..].to_string());
                    format!("{name} {} {}", matches.get(it.matchType as usize).unwrap_or(&"?"), value(&it.conditionValue))
                }).collect()
            };
            let name = text(filter.displayData.name);
            lines.push(((group, weight), format!("{group:x} {weight:016x} {action} f{:x} \"{name}\" [{}]", filter.flags, conditions.join("; "))));
        }
        lines.sort();
        for (_, line) in lines.iter().rev() { println!("| {line}"); }
    }
}
