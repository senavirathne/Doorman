//! Runs Doorman as a service. Windows starts it before anyone logs in, and again after a crash.

use std::ffi::c_void;
use std::io;
use std::mem;
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

use doorman_network::log;
use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW,
};
use windows_sys::core::PWSTR;

use super::firewall::{self, Settings};

const NAME: &str = "DoormanTrial";

static SETTINGS: OnceLock<Settings> = OnceLock::new();
static STATUS: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Returns when the service has ended.
pub fn run(settings: Settings) -> io::Result<()> {
    let _ = SETTINGS.set(settings);
    let mut name = wide(NAME);
    // SAFETY: the empty entry is valid, and marks the end. The name lives longer than the call.
    unsafe {
        let mut services: [SERVICE_TABLE_ENTRYW; 2] = mem::zeroed();
        services[0].lpServiceName = name.as_mut_ptr();
        services[0].lpServiceProc = Some(service);
        if StartServiceCtrlDispatcherW(services.as_ptr()) == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

unsafe extern "system" fn service(_: u32, _: *mut PWSTR) {
    // SAFETY: the name ends with a 0.
    let status = unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(on_control), ptr::null()) };
    STATUS.store(status, Ordering::Relaxed);
    report(SERVICE_START_PENDING, NO_ERROR);
    let settings = SETTINGS.get().expect("this is set before the service starts").clone();
    let result = firewall::run(settings, || report(SERVICE_RUNNING, NO_ERROR));
    let error = result.err().map_or(NO_ERROR, |error| {
        log!("problem\t{error}");
        error.raw_os_error().unwrap_or(1) as u32
    });
    report(SERVICE_STOPPED, error);
}

unsafe extern "system" fn on_control(control: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, NO_ERROR);
            let _ = firewall::stop(); // without it, Windows ends the process after a while
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

fn report(state: u32, error: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: error,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 10_000,
    };
    // SAFETY: Windows has handed over the handle, which needs no closing.
    unsafe { SetServiceStatus(STATUS.load(Ordering::Relaxed), &status) };
}
