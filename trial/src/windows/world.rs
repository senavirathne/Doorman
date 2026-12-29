//! A network with servers of its own, in one program: an adapter, and behind it a line with a certain speed and delay. So
//! tests need neither the internet nor a second computer, and always find the same conditions.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use doorman_network::packet::{Packet, Protocol};
use doorman_network::redirect::Redirect;
use doorman_network::windows::filter::{Condition, Direction, Filters, Verdict};
use doorman_network::windows::wintun::Adapter;
use doorman_network::windows::{interfaces, library, listen, set_up};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer, TIMER_ALL_ACCESS,
};

use crate::line::Line;
use crate::server;

const ADAPTER: u128 = 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7e02;
/// So that packets only get lost on the line. Windows Server leaves in the adapter what the servers haven't read yet.
const ROOM: u32 = 64 << 20;
const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c03;
/// The place of their group, as a VPN would have it.
const AFTER_DOORMAN: u16 = u16::MAX - 64;
const ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(10, 255, 78, 1)), IpAddr::V6(Ipv6Addr::new(0xfd6f, 0x1c0a, 0x527e, 0x78, 0, 0, 0, 1))];
/// Nobody has these on the internet. All of them lead to the servers here.
const NETWORKS: [&str; 2] = ["198.18.0.0/15", "2001:db8::/32"];
/// As in most networks.
const MTU: u32 = 1500;

pub struct Settings {
    pub bits_per_second: u64,
    /// For each direction.
    pub delay: Duration,
    pub time: Duration,
}

pub fn run(settings: &Settings) -> io::Result<()> {
    let adapter = Arc::new(Adapter::create(&library()?, "Doorman test network", ADAPTER, ROOM)?);
    set_up(&adapter, ADDRESSES, MTU)?;
    let filters = Filters::while_running(FILTERS, AFTER_DOORMAN)?;
    filters.add(Verdict::PermitForGood, 15, Direction::In, &[Condition::Through(adapter.luid())])?;

    let runtime = Runtime::new()?;
    let (listeners, redirects) = listen(runtime.handle(), ADDRESSES)?;
    let redirects = Arc::new(redirects);
    for (listener, number) in listeners.into_iter().zip(0..) {
        runtime.spawn(accept(listener, redirects.clone(), number));
    }
    for prefix in NETWORKS {
        interfaces::add_route(prefix.parse().expect("this is a prefix"), interfaces::index(adapter.luid())?, None, 0)?;
    }
    println!("ready");

    let line = || Line::new(settings.bits_per_second, settings.delay);
    let mut world = World { adapter: &adapter, redirects: &redirects, up: line(), down: line() };
    let (timer, end) = (Timer::new()?, Instant::now() + settings.time);
    while Instant::now() < end {
        if !world.pass()? {
            let due = [world.up.due(), world.down.due()].into_iter().flatten().min().unwrap_or(end).min(end);
            timer.set(due.saturating_duration_since(Instant::now()))?;
            adapter.wait(Some(timer.0))?;
        }
    }
    println!(
        "lost: {} on the way there, {} back, {} without room",
        world.up.lost(),
        world.down.lost(),
        adapter.refused()
    );
    runtime.shutdown_background();
    Ok(())
}

async fn accept(listener: TcpListener, redirects: Arc<Vec<Redirect>>, number: usize) {
    while let Ok((stream, other_end)) = listener.accept().await {
        let redirects = redirects.clone();
        tokio::spawn(async move {
            if let Some(ends) = redirects[number].original(other_end) {
                let _ = server::serve(stream, ends.destination.port()).await; // apps may leave whenever they want
                redirects[number].end(other_end);
            }
        });
    }
}

struct World<'a> {
    adapter: &'a Adapter,
    redirects: &'a [Redirect],
    up: Line,
    down: Line,
}

impl World<'_> {
    /// Moves what can be moved now. Returns false if there was nothing.
    fn pass(&mut self) -> io::Result<bool> {
        const MOST: usize = 256; // so that no direction has to wait for the other
        let mut has_moved = false;
        for _ in 0..MOST {
            let Some(mut bytes) = self.adapter.try_receive()? else { break };
            has_moved = true;
            self.take(&mut bytes);
        }
        let now = Instant::now();
        while let Some(mut bytes) = self.up.leave(now) {
            has_moved = true;
            self.arrive(&mut bytes);
        }
        while let Some(bytes) = self.down.leave(now) {
            has_moved = true;
            self.hand_over(&bytes);
        }
        Ok(has_moved)
    }

    /// Puts a packet on the line: from an app, or an answer of the servers.
    fn take(&mut self, bytes: &mut [u8]) {
        let Some(mut packet) = Packet::read(bytes) else { return };
        let (ends, now) = (packet.ends(), Instant::now());
        if ends.destination.ip().is_multicast() {
            return;
        }
        let redirect = &self.redirects[usize::from(ends.source.is_ipv6())];
        let is_answer = packet.protocol() == Protocol::Tcp && redirect.is_answer(ends);
        if is_answer {
            let Some(ends) = redirect.new_ends(ends, false, now) else { return };
            packet.readdress(ends);
            self.down.enter(packet.bytes().to_vec(), now);
        } else {
            self.up.enter(packet.bytes().to_vec(), now);
        }
    }

    /// A packet has reached the servers.
    fn arrive(&mut self, bytes: &mut [u8]) {
        let Some(mut packet) = Packet::read(bytes) else { return };
        let (ends, now) = (packet.ends(), Instant::now());
        if packet.protocol() == Protocol::Udp {
            if ends.destination.port() == server::ECHO {
                packet.readdress(ends.reversed());
                self.down.enter(packet.bytes().to_vec(), now);
            }
            return;
        }
        let redirect = &self.redirects[usize::from(ends.source.is_ipv6())];
        if let Some(ends) = redirect.new_ends(ends, packet.is_first(), now) {
            packet.readdress(ends);
            self.hand_over(bytes);
        }
    }

    fn hand_over(&mut self, bytes: &[u8]) {
        self.adapter.send(bytes.len(), |room| room.copy_from_slice(bytes));
    }
}

/// Rings after half a millisecond at the latest, where others need up to fifteen.
struct Timer(HANDLE);

impl Timer {
    fn new() -> io::Result<Self> {
        // SAFETY: a timer without a name.
        let timer = unsafe {
            CreateWaitableTimerExW(ptr::null(), ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)
        };
        if timer.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(timer)) }
    }

    fn set(&self, time: Duration) -> io::Result<()> {
        let due = -((time.as_nanos() / 100) as i64); // from now, in steps of 100 ns
        // SAFETY: the timer is open, and the time lives longer than the call.
        let is_set = unsafe { SetWaitableTimer(self.0, &due, 0, None, ptr::null(), 0) } != 0;
        if is_set { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: the timer is open, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}
