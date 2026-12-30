//! look <adapter> <router> <own address>: which sockets leave through this adapter, although the routes lead elsewhere?
#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::os::windows::io::AsRawSocket;
use std::time::Duration;
use std::{env, mem, ptr, thread};

use socket2::{Domain, Protocol, Socket, Type};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::IpHelper::{ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToIndex};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::Win32::Networking::WinSock::{IP_UNICAST_IF, IPPROTO_IP, setsockopt};
use windows_sys::Win32::Security::PSECURITY_DESCRIPTOR;
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::core::GUID;

windows_link::link!("fwpuclnt.dll" "system" fn FwpmConnectionPolicyAdd0(engine: HANDLE, policy: *const FWPM_PROVIDER_CONTEXT3, version: FWP_IP_VERSION, weight: u64, count: u32, conditions: *const FWPM_FILTER_CONDITION0, rights: PSECURITY_DESCRIPTOR) -> u32);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// In ws2ipdef.h: "Set NRT interface constraint (outbound)".
const IP_NRT_INTERFACE: i32 = 74;
const SERVER: &str = "1.1.1.1";

/// Lets a policy apply until the result is dropped.
struct Policy(HANDLE);

impl Drop for Policy {
    fn drop(&mut self) {
        unsafe { FwpmEngineClose0(self.0) };
    }
}

impl Policy {
    fn new(program: &str, adapter: NET_LUID_LH, router: Option<u32>) -> Self {
        unsafe {
            let mut session: FWPM_SESSION0 = mem::zeroed();
            session.flags = FWPM_SESSION_FLAG_DYNAMIC;
            let mut engine: HANDLE = ptr::null_mut();
            assert_eq!(FwpmEngineOpen0(ptr::null(), RPC_C_AUTHN_DEFAULT as u32, ptr::null(), &session, &mut engine), 0);
            let mut app = ptr::null_mut();
            assert_eq!(FwpmGetAppIdFromFileName0(wide(program).as_ptr(), &mut app), 0, "the program");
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
            if let Some(router) = router {
                let mut to: FWPM_NETWORK_CONNECTION_POLICY_SETTING0 = mem::zeroed();
                to.r#type = FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP;
                to.value.r#type = FWP_UINT32;
                to.value.Anonymous.uint32 = router;
                settings.push(to);
            }
            let (count, first) = (settings.len() as u32, settings.as_mut_ptr());
            let mut all = FWPM_NETWORK_CONNECTION_POLICY_SETTINGS0 { numSettings: count, settings: first };
            let mut name = wide("look");
            let mut policy: FWPM_PROVIDER_CONTEXT3 = mem::zeroed();
            policy.providerContextKey = GUID::from_u128(0x7b1f0c52_6c5e_4d1b_9a37_1f0e52d64a21);
            policy.displayData.name = name.as_mut_ptr();
            policy.r#type = FWPM_NETWORK_CONNECTION_POLICY_CONTEXT;
            policy.Anonymous.networkConnectionPolicy = &mut all;
            let result =
                FwpmConnectionPolicyAdd0(engine, &policy, FWP_IP_VERSION_V4, 1, 1, &condition, ptr::null_mut());
            assert_eq!(result, 0, "the policy");
            Self(engine)
        }
    }
}

#[derive(Clone, Copy)]
struct Kind {
    name: &'static str,
    options: &'static [(i32, bool)],
    is_bound: bool,
}

const KINDS: [Kind; 9] = [
    Kind { name: "plain", options: &[], is_bound: false },
    Kind { name: "UNICAST_IF", options: &[(IP_UNICAST_IF, true)], is_bound: false },
    Kind { name: "NRT", options: &[(IP_NRT_INTERFACE, true)], is_bound: false },
    Kind { name: "NRT, host order", options: &[(IP_NRT_INTERFACE, false)], is_bound: false },
    Kind { name: "UNICAST_IF, NRT", options: &[(IP_UNICAST_IF, true), (IP_NRT_INTERFACE, true)], is_bound: false },
    Kind { name: "bound", options: &[], is_bound: true },
    Kind { name: "bound, UNICAST_IF", options: &[(IP_UNICAST_IF, true)], is_bound: true },
    Kind { name: "bound, NRT", options: &[(IP_NRT_INTERFACE, true)], is_bound: true },
    Kind { name: "bound, NRT, host order", options: &[(IP_NRT_INTERFACE, false)], is_bound: true },
];

fn attempt(kind: Kind, index: u32, own: Ipv4Addr, is_udp: bool) -> String {
    const PATIENCE: Duration = Duration::from_millis(1500);
    let run = || -> std::io::Result<String> {
        let (r#type, protocol) = if is_udp { (Type::DGRAM, Protocol::UDP) } else { (Type::STREAM, Protocol::TCP) };
        let socket = Socket::new(Domain::IPV4, r#type, Some(protocol))?;
        for &(option, is_network_order) in kind.options {
            let value = if is_network_order { index.to_be() } else { index };
            let result = unsafe {
                setsockopt(socket.as_raw_socket() as usize, IPPROTO_IP, option, (&raw const value).cast(), 4)
            };
            if result != 0 {
                return Ok(format!("no such option ({})", std::io::Error::last_os_error().raw_os_error().unwrap_or(0)));
            }
        }
        if kind.is_bound {
            socket.bind(&SocketAddr::from((own, 0)).into())?;
        }
        let server: SocketAddr = format!("{SERVER}:{}", if is_udp { 53 } else { 80 }).parse().unwrap();
        socket.connect_timeout(&server.into(), PATIENCE)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let mut stream = std::net::TcpStream::from(socket);
        let request: &[u8] = if is_udp {
            b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03org\x00\x00\x01\x00\x01"
        } else {
            b"GET / HTTP/1.0\r\n\r\n"
        };
        stream.write_all(request)?;
        let length = stream.read(&mut [0; 512])?;
        Ok(format!("yes, {length} bytes from {}", stream.local_addr()?.ip()))
    };
    run().unwrap_or_else(|error| format!("no ({:?})", error.kind()))
}

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    if words[0] == "hold" {
        let mut adapter: NET_LUID_LH = unsafe { mem::zeroed() };
        assert_eq!(unsafe { ConvertInterfaceAliasToLuid(wide(&words[2]).as_ptr(), &mut adapter) }, 0, "the adapter");
        let router = words.get(3).map(|router| u32::from_ne_bytes(router.parse::<Ipv4Addr>().unwrap().octets()));
        let _policy = Policy::new(&words[1], adapter, router);
        println!("holds a policy for {}", words[1]);
        loop {
            thread::park();
        }
    }
    let program = env::current_exe().unwrap().display().to_string();
    let (router, own): (Ipv4Addr, Ipv4Addr) = (words[1].parse().unwrap(), words[2].parse().unwrap());
    let (mut adapter, mut index): (NET_LUID_LH, u32) = unsafe { mem::zeroed() };
    unsafe {
        assert_eq!(ConvertInterfaceAliasToLuid(wide(&words[0]).as_ptr(), &mut adapter), 0, "the adapter");
        assert_eq!(ConvertInterfaceLuidToIndex(&adapter, &mut index), 0);
    }
    let policies: [(&str, Option<Option<u32>>); 4] = [
        ("no policy", None),
        ("a policy with the adapter", Some(None)),
        ("a policy with the adapter and the router", Some(Some(u32::from_ne_bytes(router.octets())))),
        ("the same, router in the other order", Some(Some(u32::from(router)))),
    ];
    for (name, policy) in policies {
        let _policy = policy.map(|router| Policy::new(&program, adapter, router));
        println!("-- {name}");
        let attempts =
            KINDS.map(|kind| [false, true].map(|is_udp| thread::spawn(move || attempt(kind, index, own, is_udp))));
        for (kind, results) in KINDS.iter().zip(attempts) {
            let [tcp, udp] = results.map(|result| result.join().unwrap());
            println!("   {:24} TCP {tcp:38} UDP {udp}", kind.name);
        }
    }
}
