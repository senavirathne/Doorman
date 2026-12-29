//! Runs a program the way that Windows runs an app from its store: it may only use what somebody has permitted.

use std::ffi::c_void;
use std::io;
use std::mem;
use std::ptr;

use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{CloseHandle, S_OK, TRUE};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{
    CreateWellKnownSid, FreeSid, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, WinCapabilityInternetClientSid,
};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::SystemServices::SE_GROUP_ENABLED;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

const MOST_BYTES_OF_A_SID: usize = 68;

/// Returns what the program has returned at its end.
pub fn run(may_use_internet: bool, command: &str) -> io::Result<u32> {
    let mut internet = [0_u8; MOST_BYTES_OF_A_SID];
    let mut capabilities = Vec::new();
    // SAFETY: all structures are valid while they are empty. What they point to stays until the program has ended, and
    // Windows gets back what it has handed over.
    unsafe {
        if may_use_internet {
            let (sid, mut size) = (internet.as_mut_ptr().cast(), internet.len() as u32);
            succeeded(CreateWellKnownSid(WinCapabilityInternetClientSid, ptr::null_mut(), sid, &mut size))?;
            capabilities.push(SID_AND_ATTRIBUTES { Sid: sid, Attributes: SE_GROUP_ENABLED as u32 });
        }
        let container = container()?;
        let mut security = SECURITY_CAPABILITIES {
            AppContainerSid: container,
            Capabilities: capabilities.as_mut_ptr(),
            CapabilityCount: capabilities.len() as u32,
            Reserved: 0,
        };
        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        let mut attributes = vec![0_u8; size];
        let mut start: STARTUPINFOEXW = mem::zeroed();
        start.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
        start.lpAttributeList = attributes.as_mut_ptr().cast();
        // The program reads and writes where this one does.
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        start.StartupInfo.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        start.StartupInfo.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        succeeded(InitializeProcThreadAttributeList(start.lpAttributeList, 1, 0, &mut size))?;
        succeeded(UpdateProcThreadAttribute(
            start.lpAttributeList,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            (&raw mut security).cast::<c_void>(),
            mem::size_of::<SECURITY_CAPABILITIES>(),
            ptr::null_mut(),
            ptr::null(),
        ))?;
        let (mut words, mut process): (_, PROCESS_INFORMATION) = (wide(command), mem::zeroed());
        let result = succeeded(CreateProcessW(
            ptr::null(),
            words.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT,
            ptr::null(),
            ptr::null(),
            &start.StartupInfo,
            &mut process,
        ));
        DeleteProcThreadAttributeList(start.lpAttributeList);
        FreeSid(container);
        result?;
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 0;
        succeeded(GetExitCodeProcess(process.hProcess, &mut code))?;
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        Ok(code)
    }
}

/// A place for the program's files, which it needs. It can be there already.
fn container() -> io::Result<PSID> {
    let (name, mut container) = (wide("DoormanTrial"), ptr::null_mut());
    // SAFETY: the name ends with a 0, and Windows hands over the number.
    unsafe {
        let result =
            CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), ptr::null(), 0, &mut container);
        if result != S_OK {
            let result = DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut container);
            if result != S_OK {
                return Err(io::Error::from_raw_os_error(result));
            }
        }
    }
    Ok(container)
}

fn succeeded(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
