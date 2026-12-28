//! Doorman on Windows, as far as the trial needs it.

use std::env;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::ptr;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};

use super::calls::Calls;
use super::filter::{Filters, Watch, name_of};
use super::guard::Guard;
use super::pings::Pings;
use super::relay::Relay;
use super::ways::Ways;
use super::wintun::{self, Adapter};
use super::{network, wide};
use crate::log;
use crate::redirect::Redirect;
use crate::routes::Prefix;
use crate::rules::Rules;

const ADAPTER: u128 = 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7e01;
const STOP: &str = "Global\\DoormanTrialStop";

/// The adapter's own addresses. The next one after each is the guest's.
const ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(10, 255, 77, 1)), IpAddr::V6(Ipv6Addr::new(0xfd6f, 0x1c0a, 0x527e, 0x77, 0, 0, 0, 1))];

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub rules: Rules,
    /// Only what goes there passes Doorman. Everything does if this is empty.
    pub only: Vec<Prefix>,
    /// The programs of VPNs that make no route to their server themselves, such as WireGuard.
    pub vpns: Vec<String>,
    /// The restrictions stay when Doorman ends in an unexpected way.
    pub is_strict: bool,
    pub refuses_quic: bool,
    pub mtu: u32,
    /// So long at most, for tests.
    pub time: Option<Duration>,
}

pub fn run(settings: &Settings) -> io::Result<()> {
    run_with(settings, || ())
}

pub fn run_with(settings: &Settings, on_ready: impl FnOnce()) -> io::Result<()> {
    let start = Instant::now();
    let stop = Stop::new()?;
    let adapter = Arc::new(Adapter::create(&library()?, "Doorman", ADAPTER)?);
    let version = adapter.driver_version();
    set_up(&adapter, ADDRESSES, settings.mtu)?;
    let ways = Arc::new(Ways::new(adapter.luid(), settings.only.clone(), settings.vpns.clone())?);
    let mut guard = Guard::new(settings, adapter.luid(), ADDRESSES[0]);
    ways.step_aside(guard.update(&ways.others(), ways.name_servers())?)?;

    let runtime = Runtime::new()?;
    let (listeners, redirects) = listen(&runtime, ADDRESSES)?;
    let (newcomers, welcomed) = mpsc::channel();
    let relay = Arc::new(Relay {
        adapter: adapter.clone(),
        ways: ways.clone(),
        calls: Calls::new(adapter.clone(), ways.clone(), runtime.handle().clone(), settings.refuses_quic)?,
        pings: Pings { adapter: adapter.clone(), ways: ways.clone(), runtime: runtime.handle().clone() },
        redirects,
        rules: settings.rules.clone(),
        throttles: Mutex::default(),
        reported: Mutex::default(),
        begun: Mutex::default(),
        newcomers,
    });
    let watching = relay.clone();
    let blocked_apps =
        settings.rules.blocked_apps.iter().filter_map(|app| Some(app.rsplit('\\').next()?.to_lowercase()));
    let (blocked_apps, told) = (blocked_apps.collect::<Vec<_>>(), Mutex::new(None));
    let rest = if settings.is_strict { "nothing gets out" } else { "Doorman only blocks apps" };
    let watch = Watch::new(move |decided| {
        // Doorman's own filters permit this for good, except for apps that it blocks.
        let is_shut_out = !decided.is_allowed
            && ADDRESSES.contains(&decided.ends.source.ip())
            && !blocked_apps.iter().any(|app| decided.app.to_lowercase().ends_with(app));
        if is_shut_out && told.lock().unwrap().replace(decided.filter) != Some(decided.filter) {
            let by = decided.filter.and_then(|filter| name_of(filter).ok()).unwrap_or_default();
            log!("problem\t{by} shuts Doorman out. Until that ends, {rest}. If this is a VPN, connect it again");
            watching.ways.look_again();
        }
        let mut reported = watching.reported.lock().unwrap();
        if decided.is_allowed && ADDRESSES.contains(&decided.ends.source.ip()) && reported.len() < 100_000 {
            reported.insert(decided.ends, (decided.app, Instant::now()));
        }
    })?;
    for listener in listeners {
        if env::var("TRIAL_ACCEPT").as_deref() == Ok("thread") {
            let (listener, relay, handle) = (listener.into_std()?, relay.clone(), runtime.handle().clone());
            listener.set_nonblocking(false)?;
            thread::spawn(move || relay.accept_here(&listener, &handle));
        } else {
            runtime.spawn(relay.clone().accept(listener));
        }
    }

    let welcoming = relay.clone();
    thread::spawn(move || welcoming.welcome(welcomed)); // it ends with this program
    thread::scope(|scope| {
        let packets = scope.spawn(|| relay.pass_packets());
        ways.update()?;
        if settings.only.is_empty() {
            ways.announce_names()?;
        }
        let on_change = || {
            ways.step_aside(guard.update(&ways.others(), ways.name_servers())?)?;
            relay.calls.move_over();
            Ok(())
        };
        let following = scope.spawn(|| ways.follow(stop.handle(), on_change));
        log!("ready\t{} ms\tWintun {version}", start.elapsed().as_millis());
        on_ready();
        stop.wait(settings.time)?;
        stop.set();
        adapter.stop();
        packets.join().expect("no part of this panics")?;
        following.join().expect("no part of this panics")
    })?;
    drop(watch);
    relay.calls.report_open();
    runtime.shutdown_timeout(Duration::from_millis(500));
    if settings.is_strict {
        Filters::remove_lasting()?; // someone has stopped Doorman, so the restrictions end too
    }
    log!(
        "stopped\t{} packets lost for want of room, {} of calls that Windows didn't take, slowest line {} µs, {} slow",
        adapter.refused(),
        relay.calls.refused(),
        crate::log::SLOWEST.load(std::sync::atomic::Ordering::Relaxed),
        crate::log::SLOW.load(std::sync::atomic::Ordering::Relaxed)
    );
    Ok(())
}

/// For when Doorman is uninstalled.
pub fn remove_driver() -> io::Result<()> {
    wintun::remove_driver(&library()?)
}

/// Lets a running Doorman end in the usual way.
pub fn stop() -> io::Result<()> {
    // SAFETY: the name ends with a 0, and the handle is closed once.
    unsafe {
        let stop = OpenEventW(EVENT_MODIFY_STATE, 0, wide(STOP).as_ptr());
        if stop.is_null() {
            return Err(io::Error::last_os_error());
        }
        SetEvent(stop);
        CloseHandle(stop);
    }
    Ok(())
}

/// Next to this program, where only administrators can put it.
pub(super) fn library() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("wintun.dll"))
}

pub(super) fn set_up(adapter: &Adapter, addresses: [IpAddr; 2], mtu: u32) -> io::Result<()> {
    let networks = ["10.0.0.0/30", "fd00::/126"].map(|text| text.parse::<Prefix>().expect("these are prefixes"));
    network::set_up(adapter.luid(), &networks, &addresses, mtu)
}

/// A listener for IPv4 and one for IPv6, on the adapter's own addresses.
pub(super) fn listen(runtime: &Runtime, addresses: [IpAddr; 2]) -> io::Result<(Vec<TcpListener>, Vec<Redirect>)> {
    let (mut listeners, mut redirects) = (Vec::new(), Vec::new());
    for address in addresses {
        let listener = runtime.block_on(async {
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                match TcpListener::bind(SocketAddr::new(address, 0)).await {
                    Err(_) if Instant::now() < end => tokio::time::sleep(Duration::from_millis(10)).await, // not there yet
                    result => return result,
                }
            }
        })?;
        redirects.push(Redirect::new(listener.local_addr()?, next(address)));
        listeners.push(listener);
    }
    Ok((listeners, redirects))
}

pub(super) fn next(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(address) => IpAddr::V4((u32::from(address) + 1).into()),
        IpAddr::V6(address) => IpAddr::V6((u128::from(address) + 1).into()),
    }
}

/// An event with a name, so that another start of this program can set it.
struct Stop(HANDLE);

// SAFETY: Windows allows the use of an event from any thread.
unsafe impl Sync for Stop {}

impl Stop {
    fn new() -> io::Result<Self> {
        // SAFETY: the name ends with a 0.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, wide(STOP).as_ptr()) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(event)) }
    }

    fn handle(&self) -> HANDLE {
        self.0
    }

    fn set(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.0) };
    }

    fn wait(&self, time: Option<Duration>) -> io::Result<()> {
        let time = time.map_or(INFINITE, |time| time.as_millis() as u32);
        // SAFETY: the event is open.
        match unsafe { WaitForSingleObject(self.0, time) } {
            WAIT_OBJECT_0 | WAIT_TIMEOUT => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        // SAFETY: the event is open, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}
