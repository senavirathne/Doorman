//! Temporary: in which order does Windows' filter take permits for good, and what can end a group without a decision?
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;
use std::{env, mem, ptr};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step { Soft, Hard, Block, HardBlock, None, NoMatch, Continue }
use Step::*;

const SITE: &str = "198.51.100.7:80";
const GROUPS: u128 = 0x7a1c0a52_7e0d_4d0b_9b63_2f4a0d5e1000;

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

unsafe fn open() -> HANDLE {
    unsafe {
        let mut engine = ptr::null_mut();
        let mut session: FWPM_SESSION0 = mem::zeroed();
        session.flags = FWPM_SESSION_FLAG_DYNAMIC;
        let error = FwpmEngineOpen0(ptr::null(), 10, ptr::null(), &session, &mut engine);
        assert_eq!(error, 0, "can't open the engine");
        engine
    }
}

unsafe fn group(engine: HANDLE, number: u128, weight: u16) -> GUID {
    unsafe {
        let key = GUID::from_u128(GROUPS + number);
        let mut name = wide("look");
        let mut new: FWPM_SUBLAYER0 = mem::zeroed();
        new.subLayerKey = key;
        new.displayData.name = name.as_mut_ptr();
        new.weight = weight;
        assert_eq!(FwpmSubLayerAdd0(engine, &new, ptr::null_mut()), 0, "can't add a group");
        key
    }
}

unsafe fn add(engine: HANDLE, layer: GUID, group: GUID, weight: u8, action: u32, flags: u32, callout: Option<GUID>) -> u32 {
    unsafe {
        let mut app = ptr::null_mut();
        let own = wide(&env::current_exe().unwrap().to_string_lossy());
        assert_eq!(FwpmGetAppIdFromFileName0(own.as_ptr(), &mut app), 0);
        let mut conditions: [FWPM_FILTER_CONDITION0; 2] = mem::zeroed();
        conditions[0].fieldKey = FWPM_CONDITION_ALE_APP_ID;
        conditions[0].conditionValue.r#type = FWP_BYTE_BLOB_TYPE;
        conditions[0].conditionValue.Anonymous.byteBlob = app;
        conditions[1].fieldKey = FWPM_CONDITION_IP_REMOTE_ADDRESS;
        conditions[1].conditionValue.r#type = FWP_UINT32;
        conditions[1].conditionValue.Anonymous.uint32 = u32::from_be_bytes([198, 51, 100, 7]);
        let mut name = wide("look");
        let mut filter: FWPM_FILTER0 = mem::zeroed();
        filter.displayData.name = name.as_mut_ptr();
        filter.layerKey = layer;
        filter.subLayerKey = group;
        filter.weight.r#type = FWP_UINT8;
        filter.weight.Anonymous.uint8 = weight;
        filter.flags = flags;
        filter.action.r#type = action;
        if let Some(callout) = callout { filter.action.Anonymous.calloutKey = callout; }
        filter.numFilterConditions = 2;
        filter.filterCondition = conditions.as_mut_ptr();
        let error = FwpmFilterAdd0(engine, &filter, ptr::null_mut(), ptr::null_mut());
        FwpmFreeMemory0((&raw mut app).cast());
        error
    }
}

fn tcp() -> &'static str {
    let site: SocketAddr = SITE.parse().unwrap();
    match TcpStream::connect_timeout(&site, Duration::from_millis(120)) {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => "blocked",
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => "allowed",
        Err(error) => { println!("  {error}"); "?" }
        Ok(_) => "connected",
    }
}

fn udp(connects: bool) -> String {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    let result = if connects { socket.connect(SITE).and_then(|()| socket.send(b"x")) } else { socket.send_to(b"x", SITE) };
    result.map_or_else(|error| format!("error {:?}", error.raw_os_error()), |_| "sent".into())
}

unsafe fn attempt(steps: [&[Step]; 3]) {
    unsafe {
        let engine = open();
        let mut errors = String::new();
        for (number, (steps, weight)) in steps.iter().zip([0xff00u16, 0xf000, 0xe000]).enumerate() {
            let key = group(engine, number as u128, weight);
            for (at, step) in steps.iter().enumerate() {
                let (action, flags) = match step {
                    Soft => (FWP_ACTION_PERMIT, 0),
                    Hard => (FWP_ACTION_PERMIT, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT),
                    Block => (FWP_ACTION_BLOCK, 0),
                    HardBlock => (FWP_ACTION_BLOCK, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT),
                    None => (FWP_ACTION_NONE, 0),
                    NoMatch => (FWP_ACTION_NONE_NO_MATCH, 0),
                    Continue => (FWP_ACTION_CONTINUE, 0),
                };
                let error = add(engine, FWPM_LAYER_ALE_AUTH_CONNECT_V4, key, 15 - at as u8, action, flags, Option::None);
                if error != 0 { errors += &format!(" {step:?}: error {error:#x}"); }
            }
        }
        println!("{:<9} {:?} | {:?} | {:?}{errors}", tcp(), steps[0], steps[1], steps[2]);
        FwpmEngineClose0(engine);
    }
}

unsafe fn callouts() {
    unsafe {
        let engine = open();
        let mut template: FWPM_CALLOUT_ENUM_TEMPLATE0 = mem::zeroed();
        template.layerKey = FWPM_LAYER_ALE_AUTH_CONNECT_V4;
        let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut::<*mut FWPM_CALLOUT0>(), 0);
        assert_eq!(FwpmCalloutCreateEnumHandle0(engine, &template, &mut search), 0);
        assert_eq!(FwpmCalloutEnum0(engine, search, 100, &mut found, &mut count), 0);
        for at in 0..count as usize {
            let callout = &**found.add(at);
            let text = callout.displayData.name;
            let length = (0..).take_while(|&at| *text.add(at) != 0).count();
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            println!("callout {:08x} flags {:x} {name}", callout.calloutKey.data1, callout.flags);
        }
        FwpmCalloutDestroyEnumHandle0(engine, search);
        FwpmEngineClose0(engine);
    }
}

unsafe fn redirect() {
    unsafe {
        println!("== A filter at the layer where connections can be redirected");
        println!("without   tcp {}, udp connected {}, udp {}", tcp(), udp(true), udp(false));
        for (name, layer) in [("redirect", FWPM_LAYER_ALE_CONNECT_REDIRECT_V4), ("connect", FWPM_LAYER_ALE_AUTH_CONNECT_V4), ("flow", FWPM_LAYER_ALE_FLOW_ESTABLISHED_V4)] {
            let engine = open();
            let key = group(engine, 9, 0xfe00);
            let error = add(engine, layer, key, 15, FWP_ACTION_BLOCK, 0, Option::None);
            println!("{name:<9} error {error:#x}: tcp {}, udp connected {}, udp {}", tcp(), udp(true), udp(false));
            FwpmEngineClose0(engine);
        }
    }
}

fn main() {
    unsafe {
        println!("== What gets through, by the steps in three groups, the first one first");
        let rows: &[[&[Step]; 3]] = &[
            [&[], &[], &[]],
            [&[], &[], &[Block]],
            [&[Soft], &[], &[Block]],
            [&[Hard], &[], &[Block]],
            [&[], &[Hard], &[Block]],
            [&[Soft], &[Hard], &[Block]],
            [&[Soft], &[Hard], &[HardBlock]],
            [&[Hard], &[Hard], &[Block]],
            [&[Hard], &[Soft], &[Block]],
            [&[Block], &[Hard], &[]],
            [&[None], &[Hard], &[Block]],
            [&[NoMatch], &[Hard], &[Block]],
            [&[Continue], &[Hard], &[Block]],
            [&[None, Block], &[Hard], &[]],
            [&[NoMatch, Block], &[Hard], &[]],
            [&[Continue, Block], &[Hard], &[]],
            [&[None, Block], &[], &[]],
            [&[NoMatch, Block], &[], &[]],
        ];
        for row in rows { attempt(*row); }
        redirect();
        callouts();
    }
}
