//! Blocks what goes to one IPv4 address, in one layer of Windows' filter, for some seconds: `layers <layer> <address> <seconds>`.
//! So we see which layers know the packets that Windows passes on for others.
#![cfg(windows)]

use std::net::Ipv4Addr;
use std::{env, mem, ptr, thread, time::Duration};

use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    let address: Ipv4Addr = words[1].parse().unwrap();
    let (to, from) = (FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_CONDITION_IP_LOCAL_ADDRESS);
    let (layer, field) = match words[0].as_str() {
        "connect" => (FWPM_LAYER_ALE_AUTH_CONNECT_V4, to),
        "forward" => (FWPM_LAYER_IPFORWARD_V4, FWPM_CONDITION_IP_DESTINATION_ADDRESS),
        "forward-back" => (FWPM_LAYER_IPFORWARD_V4, FWPM_CONDITION_IP_SOURCE_ADDRESS),
        "out-packet" => (FWPM_LAYER_OUTBOUND_IPPACKET_V4, to),
        "out-transport" => (FWPM_LAYER_OUTBOUND_TRANSPORT_V4, to),
        // A packet for somebody else comes in with its destination as the local address.
        "in-packet" => (FWPM_LAYER_INBOUND_IPPACKET_V4, from),
        "in-transport" => (FWPM_LAYER_INBOUND_TRANSPORT_V4, from),
        "in-packet-back" => (FWPM_LAYER_INBOUND_IPPACKET_V4, to),
        "in-transport-back" => (FWPM_LAYER_INBOUND_TRANSPORT_V4, to),
        other => panic!("{other}?"),
    };
    let check = |what: &str, result: u32| {
        if result != 0 {
            println!("{what}: {result:#x}");
        }
    };
    unsafe {
        let mut engine = ptr::null_mut();
        let mut session: FWPM_SESSION0 = mem::zeroed();
        session.flags = FWPM_SESSION_FLAG_DYNAMIC;
        check("open", FwpmEngineOpen0(ptr::null(), 0xffff_ffff, ptr::null(), &session, &mut engine));
        let mut name: Vec<u16> = "Layers\0".encode_utf16().collect();
        let group = GUID::from_u128(0x0a1b_2c3d_4e5f_6071_8293_a4b5_c6d7_e8f9);
        let mut sublayer: FWPM_SUBLAYER0 = mem::zeroed();
        (sublayer.subLayerKey, sublayer.displayData.name, sublayer.weight) = (group, name.as_mut_ptr(), u16::MAX);
        check("group", FwpmSubLayerAdd0(engine, &sublayer, ptr::null_mut()));
        let mut range = FWP_V4_ADDR_AND_MASK { addr: address.into(), mask: u32::MAX };
        let mut condition: FWPM_FILTER_CONDITION0 = mem::zeroed();
        (condition.fieldKey, condition.matchType) = (field, FWP_MATCH_EQUAL);
        condition.conditionValue.r#type = FWP_V4_ADDR_MASK;
        condition.conditionValue.Anonymous.v4AddrMask = &mut range;
        let mut filter: FWPM_FILTER0 = mem::zeroed();
        (filter.displayData.name, filter.layerKey, filter.subLayerKey) = (name.as_mut_ptr(), layer, group);
        (filter.numFilterConditions, filter.filterCondition) = (1, &mut condition);
        filter.action.r#type = FWP_ACTION_BLOCK;
        check("filter", FwpmFilterAdd0(engine, &filter, ptr::null_mut(), ptr::null_mut()));
        println!("ready");
        thread::sleep(Duration::from_secs(words[2].parse().unwrap()));
    }
}
