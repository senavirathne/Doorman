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
use windows_sys::Win32::Networking::WinSock::{
    IP_UNICAST_IF, IPPROTO_IP, SIO_INDEX_BIND, SIO_UCAST_IF, SO_DONTROUTE, SOL_SOCKET, WSAIoctl, getsockopt, setsockopt,
};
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
    fn new(program: &str, adapter: NET_LUID_LH, router: std::option::Option<u32>) -> Self {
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
enum Step {
    /// An option for IPv4, with the number of the adapter in the order of the network, or of this PC.
    Option(i32, bool),
    /// The same with the adapter's long number (LUID).
    Long(i32),
    /// An option of the socket itself.
    Socket(i32),
    Control(u32, bool),
    Bind,
}
use Step::*;

const KINDS: [(&str, &[Step]); 14] = [
    ("plain", &[]),
    ("UNICAST_IF", &[Option(IP_UNICAST_IF, true)]),
    ("bound", &[Bind]),
    ("bound, UNICAST_IF", &[Bind, Option(IP_UNICAST_IF, true)]),
    ("NRT long", &[Long(IP_NRT_INTERFACE)]),
    ("bound, NRT long", &[Bind, Long(IP_NRT_INTERFACE)]),
    ("UNICAST_IF, NRT long", &[Option(IP_UNICAST_IF, true), Long(IP_NRT_INTERFACE)]),
    ("SIO_INDEX_BIND", &[Control(SIO_INDEX_BIND, false)]),
    ("SIO_INDEX_BIND, network", &[Control(SIO_INDEX_BIND, true)]),
    ("SIO_UCAST_IF", &[Control(SIO_UCAST_IF, false)]),
    ("SIO_UCAST_IF, network", &[Control(SIO_UCAST_IF, true)]),
    ("bound, SIO_INDEX_BIND", &[Bind, Control(SIO_INDEX_BIND, false)]),
    ("DONTROUTE", &[Socket(SO_DONTROUTE)]),
    ("bound, DONTROUTE", &[Bind, Socket(SO_DONTROUTE)]),
];

fn code() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn attempt(steps: &[Step], index: u32, long: u64, own: Ipv4Addr, is_udp: bool) -> String {
    const PATIENCE: Duration = Duration::from_millis(1200);
    let run = || -> std::io::Result<String> {
        let (r#type, protocol) = if is_udp { (Type::DGRAM, Protocol::UDP) } else { (Type::STREAM, Protocol::TCP) };
        let socket = Socket::new(Domain::IPV4, r#type, Some(protocol))?;
        let handle = socket.as_raw_socket() as usize;
        for step in steps {
            let number = |is_network_order: bool| if is_network_order { index.to_be() } else { index };
            let result = unsafe {
                match *step {
                    Option(option, order) => {
                        setsockopt(handle, IPPROTO_IP, option, ptr::from_ref(&number(order)).cast(), 4)
                    }
                    Long(option) => setsockopt(handle, IPPROTO_IP, option, (&raw const long).cast(), 8),
                    Socket(option) => setsockopt(handle, SOL_SOCKET, option, ptr::from_ref(&1u32).cast(), 4),
                    Control(control, order) => {
                        let (value, mut length) = (number(order), 0);
                        WSAIoctl(
                            handle,
                            control,
                            (&raw const value).cast(),
                            4,
                            ptr::null_mut(),
                            0,
                            &mut length,
                            ptr::null_mut(),
                            None,
                        )
                    }
                    Bind => socket.bind(&SocketAddr::from((own, 0)).into()).map_or(-1, |()| 0),
                }
            };
            if result != 0 {
                return Ok(format!("refused ({})", code()));
            }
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
        Ok(format!("YES, {length} bytes from {}", stream.local_addr()?.ip()))
    };
    run().unwrap_or_else(|error| format!("no ({:?})", error.kind()))
}

/// Which sizes does the option take?
fn sizes(long: u64) {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).unwrap();
    let handle = socket.as_raw_socket() as usize;
    let mut value = [0u8; 64];
    value[..8].copy_from_slice(&long.to_ne_bytes());
    let results: Vec<String> = (0..=64)
        .map(|size| {
            let result = unsafe { setsockopt(handle, IPPROTO_IP, IP_NRT_INTERFACE, value.as_ptr(), size) };
            format!("{size}: {}", if result == 0 { 0 } else { code() })
        })
        .collect();
    println!("sizes for NRT: {}", results.join(", "));
    let (mut length, mut answer) = (64, [0u8; 64]);
    let result = unsafe { getsockopt(handle, IPPROTO_IP, IP_NRT_INTERFACE, answer.as_mut_ptr(), &mut length) };
    println!("reading NRT: {} with {length} bytes: {answer:x?}", if result == 0 { 0 } else { code() });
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
    let long = unsafe { adapter.Value };
    sizes(long);
    type Router = std::option::Option<u32>;
    let policies: [(&str, std::option::Option<Router>); 4] = [
        ("no policy", None),
        ("a policy with the adapter", Some(None)),
        ("a policy with the adapter and the router", Some(Some(u32::from_ne_bytes(router.octets())))),
        ("the same, router in the other order", Some(Some(u32::from(router)))),
    ];
    for (name, policy) in policies {
        let _policy = policy.map(|router| Policy::new(&program, adapter, router));
        println!("-- {name}");
        let attempts = KINDS.map(|(_, steps)| {
            [false, true].map(|is_udp| thread::spawn(move || attempt(steps, index, long, own, is_udp)))
        });
        for ((kind, _), results) in KINDS.iter().zip(attempts) {
            let [tcp, udp] = results.map(|result| result.join().unwrap());
            println!("   {kind:24} TCP {tcp:32} UDP {udp}");
        }
    }
}
