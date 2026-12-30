//! look <program> <adapter> [<router> [host]]: while this runs, the program's connections over IPv4 leave through this adapter.
#![cfg(windows)]

use std::net::Ipv4Addr;
use std::{env, mem, process, ptr, thread};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::IpHelper::ConvertInterfaceAliasToLuid;
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::Win32::Security::PSECURITY_DESCRIPTOR;
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::core::GUID;

windows_link::link!("fwpuclnt.dll" "system" fn FwpmConnectionPolicyAdd0(engine: HANDLE, policy: *const FWPM_PROVIDER_CONTEXT3, version: FWP_IP_VERSION, weight: u64, count: u32, conditions: *const FWPM_FILTER_CONDITION0, rights: PSECURITY_DESCRIPTOR) -> u32);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    unsafe {
        let mut adapter: NET_LUID_LH = mem::zeroed();
        assert_eq!(ConvertInterfaceAliasToLuid(wide(&words[1]).as_ptr(), &mut adapter), 0, "the adapter");
        let mut session: FWPM_SESSION0 = mem::zeroed();
        session.flags = FWPM_SESSION_FLAG_DYNAMIC;
        let mut engine: HANDLE = ptr::null_mut();
        assert_eq!(FwpmEngineOpen0(ptr::null(), RPC_C_AUTHN_DEFAULT as u32, ptr::null(), &session, &mut engine), 0, "the engine");
        let mut app = ptr::null_mut();
        assert_eq!(FwpmGetAppIdFromFileName0(wide(&words[0]).as_ptr(), &mut app), 0, "the program");
        let mut condition: FWPM_FILTER_CONDITION0 = mem::zeroed();
        condition.fieldKey = FWPM_CONDITION_ALE_APP_ID;
        condition.matchType = FWP_MATCH_EQUAL;
        condition.conditionValue.r#type = FWP_BYTE_BLOB_TYPE;
        condition.conditionValue.Anonymous.byteBlob = app;

        let mut number = adapter.Value;
        let mut settings = Vec::new();
        let mut through: FWPM_NETWORK_CONNECTION_POLICY_SETTING0 = mem::zeroed();
        through.r#type = FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE;
        through.value.r#type = FWP_UINT64;
        through.value.Anonymous.uint64 = &mut number;
        settings.push(through);
        if let Some(router) = words.get(2) {
            let router: Ipv4Addr = router.parse().unwrap();
            let mut to: FWPM_NETWORK_CONNECTION_POLICY_SETTING0 = mem::zeroed();
            to.r#type = FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP;
            to.value.r#type = FWP_UINT32;
            to.value.Anonymous.uint32 =
                if words.len() > 3 { u32::from(router) } else { u32::from_ne_bytes(router.octets()) };
            settings.push(to);
        }
        let mut all = FWPM_NETWORK_CONNECTION_POLICY_SETTINGS0 {
            numSettings: settings.len() as u32,
            settings: settings.as_mut_ptr(),
        };
        let mut name = wide("Doorman");
        let mut policy: FWPM_PROVIDER_CONTEXT3 = mem::zeroed();
        policy.providerContextKey = GUID::from_u128(0x7b1f0c52_6c5e_4d1b_9a37_1f0e52d64a21);
        policy.displayData.name = name.as_mut_ptr();
        policy.r#type = FWPM_NETWORK_CONNECTION_POLICY_CONTEXT;
        policy.Anonymous.networkConnectionPolicy = &mut all;
        let result = FwpmConnectionPolicyAdd0(engine, &policy, FWP_IP_VERSION_V4, 1, 1, &condition, ptr::null_mut());
        println!("the policy: {result:#x}");
        if result != 0 {
            process::exit(1);
        }
    }
    loop {
        thread::park();
    }
}
