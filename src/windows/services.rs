//! The services of Windows. Many of them share one program, so only their names say what it does.

use std::collections::HashMap;
use std::io;
use std::ptr;
use std::slice;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};

/// The name and the title of each service, by its process.
type Services = HashMap<u32, Vec<(String, String)>>;

/// Those that run in this process.
pub fn of(process: u32) -> Vec<(String, String)> {
    /// A service seldom starts or stops, and a list takes a few milliseconds.
    const LONGEST_USE: Duration = Duration::from_secs(10);
    static LAST: LazyLock<Mutex<Option<(Instant, Services)>>> = LazyLock::new(Mutex::default);
    let mut last = LAST.lock().unwrap();
    if last.as_ref().is_none_or(|(time, _)| time.elapsed() > LONGEST_USE) {
        *last = Some((Instant::now(), running().unwrap_or_default()));
    }
    last.as_ref().and_then(|(_, services)| services.get(&process).cloned()).unwrap_or_default()
}

fn running() -> io::Result<Services> {
    let mut services = Services::new();
    // SAFETY: the buffer has the stated size. Windows fills it with so many entries, whose texts are in it too and end with
    // a 0. The handle is closed once.
    unsafe {
        let manager = OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE);
        if manager.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0u64; 32 * 1024];
        let (mut next, mut result) = (0, 0);
        while result == 0 {
            let (size, mut missing, mut count) = (size_of_val(buffer.as_slice()) as u32, 0, 0);
            result = EnumServicesStatusExW(
                manager,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                buffer.as_mut_ptr().cast(),
                size,
                &mut missing,
                &mut count,
                &mut next,
                ptr::null(),
            );
            let error = io::Error::last_os_error();
            if result == 0 && error.raw_os_error() != Some(ERROR_MORE_DATA as i32) {
                CloseServiceHandle(manager);
                return Err(error);
            }
            let entries = buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
            for service in slice::from_raw_parts(entries, count as usize) {
                let names = (text(service.lpServiceName), text(service.lpDisplayName));
                services.entry(service.ServiceStatusProcess.dwProcessId).or_default().push(names);
            }
        }
        CloseServiceHandle(manager);
    }
    Ok(services)
}

/// # Safety
/// The text has to be there, and end with a 0.
unsafe fn text(text: *const u16) -> String {
    // SAFETY: as the caller says.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}
