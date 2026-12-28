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
use super::filter::{Condition, Direction, Filters, Verdict, Watch};
use super::pings::Pings;
use super::relay::Relay;
use super::ways::Ways;
use super::wintun::{self, Adapter};
use super::{network, wide};
use crate::log;
use crate::redirect::Redirect;
use crate::routes::{Prefix, Route};
use crate::rules::Rules;

const ADAPTER: u128 = 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7e01;
const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c01;
const STOP: &str = "Global\\DoormanTrialStop";

/// The adapter's own addresses. The next one after each is the guest's.
const ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(10, 255, 77, 1)), IpAddr::V6(Ipv6Addr::new(0xfd6f, 0x1c0a, 0x527e, 0x77, 0, 0, 0, 1))];

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub rules: Rules,
    /// Only what goes there passes Doorman. Everything does if this is empty.
    pub only: Vec<Prefix>,
    /// Programs that may go around Doorman, such as a VPN.
    pub around: Vec<String>,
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
    let ways = Arc::new(Ways::new(adapter.luid(), settings.only.clone())?);

    let mut filters = Filters::while_running(FILTERS)?;
    filters.add(Verdict::PermitForGood, 15, Direction::In, &[Condition::Through(adapter.luid()), own_program()?])?;
    guard(&mut filters, settings, Some(adapter.luid()))?;
    if settings.is_strict {
        guard(&mut Filters::lasting()?, settings, None)?;
    }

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
    let watch = Watch::new(move |decided| {
        let mut reported = watching.reported.lock().unwrap();
        if decided.is_allowed && ADDRESSES.contains(&decided.ends.source.ip()) && reported.len() < 100_000 {
            reported.insert(decided.ends, (decided.app, Instant::now()));
        }
    })?;
    for listener in listeners {
        runtime.spawn(relay.clone().accept(listener));
    }

    let welcoming = relay.clone();
    thread::spawn(move || welcoming.welcome(welcomed)); // it ends with this program
    thread::scope(|scope| {
        let packets = scope.spawn(|| relay.pass_packets());
        ways.update()?;
        let following = scope.spawn(|| ways.follow(stop.handle()));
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
        "stopped\t{} packets lost for want of room, {} of calls that Windows didn't take",
        adapter.refused(),
        relay.calls.refused()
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

/// Nothing goes around Doorman, except for what a PC needs for its own network. Without the adapter, nothing leaves at all.
fn guard(filters: &mut Filters, settings: &Settings, adapter: Option<u64>) -> io::Result<()> {
    let mut add = |verdict, weight, conditions: &[Condition]| filters.add(verdict, weight, Direction::Out, conditions);
    add(Verdict::Permit, 15, &[own_program()?])?;
    add(Verdict::Permit, 14, &[Condition::WithinThisPc])?;
    for app in &settings.rules.blocked_apps {
        add(Verdict::Block, 13, &[Condition::App(app.clone())])?;
    }
    if let Some(adapter) = adapter {
        add(Verdict::PermitForGood, 12, &[Condition::Through(adapter)])?;
    }
    for app in &settings.around {
        add(Verdict::Permit, 11, &[Condition::App(app.clone())])?;
    }
    for prefix in &settings.only {
        add(Verdict::Block, 1, &[Condition::To(*prefix)])?;
    }
    if settings.only.is_empty() {
        const UDP: u8 = 17;
        for icmp in [1, 58] {
            add(Verdict::Permit, 10, &[Condition::Protocol(icmp)])?; // pings, which Windows sends for Doorman
        }
        for port in [67, 547] {
            add(Verdict::Permit, 10, &[Condition::Protocol(UDP), Condition::ToPort(port)])?; // the own address (DHCP)
        }
        for prefix in own_networks()? {
            add(Verdict::Permit, 10, &[Condition::To(prefix)])?;
        }
        add(Verdict::Block, 1, &[])?;
    }
    Ok(())
}

/// Where the devices around are, such as printers and the router.
fn own_networks() -> io::Result<Vec<Prefix>> {
    let always = ["224.0.0.0/4", "255.255.255.255/32", "169.254.0.0/16", "ff00::/8", "fe80::/10"];
    let mut prefixes: Vec<Prefix> = always.iter().map(|text| text.parse().expect("these are prefixes")).collect();
    let is_network = |route: &Route| route.is_own_network && route.prefix.length() < 31 && route.prefix.length() > 0;
    for route in network::routes()?.into_iter().filter(is_network) {
        if !prefixes.contains(&route.prefix) && !route.prefix.address().is_loopback() {
            prefixes.push(route.prefix);
        }
    }
    Ok(prefixes)
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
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

fn next(address: IpAddr) -> IpAddr {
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
