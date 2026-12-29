//! Temporary: which sessions with Windows' filter keep its lock after their program was killed?
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, mem, ptr, thread};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

const GROUP: u128 = 0x7a1c0a52_7e0d_4d0b_9b63_2f4a0d5e2000;

fn ok(error: u32) { assert_eq!(error, 0, "error {error:#x}"); }

unsafe fn open(flags: u32, wait: u32) -> HANDLE {
    unsafe {
        let mut engine = ptr::null_mut();
        let mut session: FWPM_SESSION0 = mem::zeroed();
        session.flags = flags;
        session.txnWaitTimeoutInMSec = wait;
        ok(FwpmEngineOpen0(ptr::null(), 10, ptr::null(), &session, &mut engine));
        engine
    }
}

/// A group with some filters that let everything through.
unsafe fn fill(engine: HANDLE, number: u128, count: u64) {
    unsafe {
        let mut name: Vec<u16> = "look".encode_utf16().chain([0]).collect();
        let mut group: FWPM_SUBLAYER0 = mem::zeroed();
        group.subLayerKey = GUID::from_u128(GROUP + number);
        group.displayData.name = name.as_mut_ptr();
        ok(FwpmSubLayerAdd0(engine, &group, ptr::null_mut()));
        for _ in 0..count {
            let mut filter: FWPM_FILTER0 = mem::zeroed();
            filter.displayData.name = name.as_mut_ptr();
            filter.layerKey = FWPM_LAYER_ALE_AUTH_CONNECT_V4;
            filter.subLayerKey = group.subLayerKey;
            filter.action.r#type = FWP_ACTION_PERMIT;
            ok(FwpmFilterAdd0(engine, &filter, ptr::null_mut(), ptr::null_mut()));
        }
    }
}

unsafe extern "system" fn on_change(_: *mut core::ffi::c_void, _: *const FWPM_FILTER_CHANGE0) {}

unsafe fn subscribe(engine: HANDLE) {
    unsafe {
        let mut template: FWPM_FILTER_ENUM_TEMPLATE0 = mem::zeroed();
        template.layerKey = FWPM_LAYER_ALE_AUTH_CONNECT_V4;
        template.enumType = FWP_FILTER_ENUM_OVERLAPPING;
        template.actionMask = u32::MAX;
        let mut wanted: FWPM_FILTER_SUBSCRIPTION0 = mem::zeroed();
        wanted.enumTemplate = &mut template;
        wanted.flags = FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_ADD | FWPM_SUBSCRIPTION_FLAG_NOTIFY_ON_DELETE;
        let mut subscription = ptr::null_mut();
        ok(FwpmFilterSubscribeChanges0(engine, &wanted, Some(on_change), ptr::null_mut(), &mut subscription));
    }
}

unsafe fn hold(kind: &str) {
    const DYNAMIC: u32 = FWPM_SESSION_FLAG_DYNAMIC;
    unsafe {
        let begin = |engine| ok(FwpmTransactionBegin0(engine, 0));
        match kind {
            // One session with an open change, and nothing else.
            "alone" => { let b = open(DYNAMIC, 5000); begin(b); fill(b, 1, 5); }
            // An older session has filters that go with it.
            "older" => { let a = open(DYNAMIC, 5000); fill(a, 0, 5); let b = open(DYNAMIC, 5000); begin(b); fill(b, 1, 5); }
            "older-lasting" => { let a = open(DYNAMIC, 5000); fill(a, 0, 5); let b = open(0, 5000); begin(b); fill(b, 1, 5); }
            "older-empty" => { let _a = open(DYNAMIC, 5000); let b = open(DYNAMIC, 5000); begin(b); fill(b, 1, 5); }
            "newer" => { let b = open(DYNAMIC, 5000); let a = open(DYNAMIC, 5000); fill(a, 0, 5); begin(b); fill(b, 1, 5); }
            // The same session has filters, and an open change.
            "same" => { let a = open(DYNAMIC, 5000); fill(a, 0, 5); begin(a); fill(a, 1, 5); }
            "watch" => { let a = open(0, 5000); subscribe(a); let b = open(DYNAMIC, 5000); begin(b); fill(b, 1, 5); }
            _ => panic!("unknown"),
        }
        println!("holding");
        thread::sleep(Duration::from_secs(300));
    }
}

unsafe fn is_free() -> Result<(), u32> {
    unsafe {
        let engine = open(0, 500);
        let error = FwpmTransactionBegin0(engine, 0);
        if error == 0 { FwpmTransactionAbort0(engine); }
        FwpmEngineClose0(engine);
        if error == 0 { Ok(()) } else { Err(error) }
    }
}

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    unsafe {
        if words[0] == "hold" { return hold(&words[1]); }
        for round in 0..3 {
            let mut child = Command::new(env::current_exe().unwrap()).args(["hold", &words[0]]).stdout(Stdio::piped()).spawn().unwrap();
            let mut line = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "holding");
            let before = is_free();
            child.kill().unwrap();
            child.wait().unwrap();
            let start = Instant::now();
            let mut last = Ok(());
            while start.elapsed() < Duration::from_secs(60) {
                last = is_free();
                if last.is_ok() { break; }
            }
            println!("== {} {round}: while it ran {before:x?}, after its end {last:x?} after {} ms", words[0], start.elapsed().as_millis());
            if last.is_err() { std::process::exit(1); }
        }
    }
}
