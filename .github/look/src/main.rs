//! Temporary: is the lock of Windows' filter free, and if not, who is there, and when does it get free?
use std::time::{Duration, Instant};
use std::{mem, ptr, slice, thread};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;

unsafe fn text(text: *const u16) -> String {
    unsafe {
        if text.is_null() { return String::new(); }
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}

unsafe fn open(wait: u32) -> HANDLE {
    unsafe {
        let mut engine = ptr::null_mut();
        let mut session: FWPM_SESSION0 = mem::zeroed();
        session.txnWaitTimeoutInMSec = wait;
        let error = FwpmEngineOpen0(ptr::null(), 10, ptr::null(), &session, &mut engine);
        assert_eq!(error, 0, "can't open the engine");
        engine
    }
}

/// Whether a change is possible within this time.
unsafe fn is_free(wait: u32) -> Result<(), u32> {
    unsafe {
        let engine = open(wait);
        let error = FwpmTransactionBegin0(engine, 0);
        if error == 0 { FwpmTransactionAbort0(engine); }
        FwpmEngineClose0(engine);
        if error == 0 { Ok(()) } else { Err(error) }
    }
}

unsafe fn sessions() {
    unsafe {
        let engine = open(300);
        let (mut search, mut found, mut count) = (ptr::null_mut(), ptr::null_mut::<*mut FWPM_SESSION0>(), 0);
        let error = FwpmSessionCreateEnumHandle0(engine, ptr::null(), &mut search);
        println!("  sessions: create {error:#x}");
        let error = FwpmSessionEnum0(engine, search, 100, &mut found, &mut count);
        println!("  sessions: enum {error:#x}, {count}");
        if error == 0 {
            for at in 0..count as usize {
                let it = &**found.add(at);
                println!("  session of process {} {} flags {:x} wait {} kernel {}", it.processId, text(it.displayData.name), it.flags, it.txnWaitTimeoutInMSec, it.kernelMode);
            }
        }
        FwpmEngineClose0(engine);
    }
}

fn main() {
    unsafe {
        let start = Instant::now();
        let Err(error) = is_free(400) else { return };
        println!("NOT FREE after 400 ms: {error:#x}");
        sessions();
        while start.elapsed() < Duration::from_secs(100) {
            if is_free(400).is_ok() {
                println!("free again after {} ms", start.elapsed().as_millis());
                std::process::exit(1);
            }
            thread::sleep(Duration::from_millis(100));
        }
        println!("still not free after {} ms", start.elapsed().as_millis());
        std::process::exit(2);
    }
}
