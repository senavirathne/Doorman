//! Windows runs the firewall as a service. It starts it with the PC, and again after a crash.

use std::ffi::c_void;
use std::io;
use std::mem;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use doorman_network::windows::{Stop, wide};
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_NOT_ACTIVE, NO_ERROR,
};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    RegisterServiceCtrlHandlerExW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
};
use windows_sys::core::{BOOL, PWSTR};

const NAME: &str = "Doorman";
const PATIENCE: Duration = Duration::from_secs(25);

/// What the service does until its stop is set. It calls the function once it is ready.
type Work = Box<dyn FnOnce(&dyn Fn()) -> io::Result<()> + Send>;

/// Windows starts the service with a function that gets nothing. So this is where it finds everything.
struct Service {
    work: Mutex<Option<Work>>,
    stop: Arc<Stop>,
    status: AtomicPtr<c_void>,
}

static SERVICE: OnceLock<Service> = OnceLock::new();

/// Does the work, and sets `stop` when someone stops the service. In a terminal, that is Control-C.
pub fn run(work: impl FnOnce(&dyn Fn()) -> io::Result<()> + Send + 'static, stop: Arc<Stop>) -> io::Result<()> {
    let work: Work = Box::new(work);
    let service = SERVICE.get_or_init(|| Service { work: Mutex::new(Some(work)), stop, status: AtomicPtr::default() });
    let mut name = wide(NAME);
    // SAFETY: the empty entry is valid, and marks the end. The name lives longer than the call.
    let was_service = unsafe {
        let mut services: [SERVICE_TABLE_ENTRYW; 2] = mem::zeroed();
        services[0].lpServiceName = name.as_mut_ptr();
        services[0].lpServiceProc = Some(main);
        StartServiceCtrlDispatcherW(services.as_ptr()) != 0
    };
    if was_service {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT as i32) {
        return Err(error);
    }
    // SAFETY: the function stays.
    unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
    service.do_work(&|| ())
}

impl Service {
    fn do_work(&self, on_ready: &dyn Fn()) -> io::Result<()> {
        let work = self.work.lock().unwrap().take().expect("this only happens once");
        work(on_ready)
    }

    fn report(&self, state: u32, error: u32) {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: error,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: 10_000,
        };
        // SAFETY: Windows has handed over the handle, which needs no closing.
        unsafe { SetServiceStatus(self.status.load(Ordering::Relaxed), &status) };
    }
}

unsafe extern "system" fn main(_: u32, _: *mut PWSTR) {
    let service = SERVICE.get().expect("this is set before the service starts");
    // SAFETY: the name ends with a 0.
    let status = unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(on_control), ptr::null()) };
    service.status.store(status, Ordering::Relaxed);
    service.report(SERVICE_START_PENDING, NO_ERROR);
    let result = service.do_work(&|| service.report(SERVICE_RUNNING, NO_ERROR));
    service
        .report(SERVICE_STOPPED, result.map_or_else(|error| error.raw_os_error().unwrap_or(1) as u32, |()| NO_ERROR));
}

unsafe extern "system" fn on_control(control: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    let service = SERVICE.get().expect("this is set before the service starts");
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            service.report(SERVICE_STOP_PENDING, NO_ERROR);
            service.stop.set();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

/// Also when someone closes the window, or logs off. Windows ends the program when this returns, so it waits for that.
unsafe extern "system" fn on_console(_: u32) -> BOOL {
    if let Some(service) = SERVICE.get() {
        service.stop.set();
        sleep(PATIENCE);
    }
    1
}

/// Stops the firewall, which puts the network back. It stays installed, so it is back when Windows restarts.
pub fn quit() -> io::Result<()> {
    let service = Handle::of_service(SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    // Windows doesn't let a service stop while it starts.
    wait_until(|| Ok(service.state()? != SERVICE_START_PENDING), "the firewall doesn't start")?;
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open, and Windows fills the status.
    if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0 {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_SERVICE_NOT_ACTIVE as i32) { Ok(()) } else { Err(error) };
    }
    wait_until(|| Ok(service.state()? == SERVICE_STOPPED), "the firewall doesn't stop")
}

/// Starts the firewall again. Returns once it works.
pub fn start() -> io::Result<()> {
    let service = Handle::of_service(SERVICE_START | SERVICE_QUERY_STATUS)?;
    // SAFETY: the service is open, and gets no words.
    if unsafe { StartServiceW(service.0, 0, ptr::null()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING as i32) {
            return Err(error);
        }
    }
    let problem = "the firewall doesn't start";
    let is_running = || match service.state()? {
        SERVICE_STOPPED => Err(io::Error::other(problem)),
        state => Ok(state == SERVICE_RUNNING),
    };
    wait_until(is_running, problem)
}

struct Handle(SC_HANDLE);

impl Handle {
    fn of_service(rights: u32) -> io::Result<Self> {
        // SAFETY: the name ends with a 0, and each handle is closed once.
        unsafe {
            let manager = Self::of(OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT))?;
            Self::of(OpenServiceW(manager.0, wide(NAME).as_ptr(), rights))
        }
    }

    fn of(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(handle)) }
    }

    fn state(&self) -> io::Result<u32> {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the service is open, and Windows fills the status.
        let result = unsafe { QueryServiceStatus(self.0, &mut status) };
        if result == 0 { Err(io::Error::last_os_error()) } else { Ok(status.dwCurrentState) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and is closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn wait_until(condition: impl Fn() -> io::Result<bool>, problem: &str) -> io::Result<()> {
    let start = Instant::now();
    while !condition()? {
        if start.elapsed() > PATIENCE {
            return Err(io::Error::other(problem));
        }
        sleep(Duration::from_millis(50));
    }
    Ok(())
}
