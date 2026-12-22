//! The firewall on macOS: pf redirects new connections here, the kernel says which app made them, and
//! an alert asks about the ones no rule covers.

mod address_changes;
mod alert;
mod packet_filter;
mod processes;

use std::ffi::CString;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{PermissionsExt, chown};
use std::ptr;
use std::sync::Arc;

use doorman::{ACTIVITY_SOCKET, Answer, Connection, Day, Firewall, Mac, Origin, RulesFile, refuse_quic};
use packet_filter::{PacketFilter, Ports};
use tokio::net::{TcpListener, UdpSocket, UnixListener};
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};

const DATA_USE: &str = "/var/db/doorman";

struct ThisMac;

impl Mac for ThisMac {
    fn origin(&self, app_end: SocketAddr) -> io::Result<Origin> {
        processes::origin(app_end)
    }

    fn ask(&self, connection: &Connection) -> Option<Answer> {
        alert::ask(connection)
    }

    fn log(&self, message: &str) {
        log(message);
    }

    fn today(&self) -> Day {
        // SAFETY: the time and the result outlive both calls, and all zeros are a valid `tm`.
        let now = unsafe {
            let mut now: libc::tm = std::mem::zeroed();
            libc::localtime_r(&libc::time(ptr::null_mut()), &mut now);
            now
        };
        Day { year: (now.tm_year + 1900) as u16, month: (now.tm_mon + 1) as u8, day: now.tm_mday as u8 }
    }
}

/// Runs until launchd or Control-C stops it.
pub fn run(rules: RulesFile) -> io::Result<()> {
    rules.load()?; // stops here if the file has a mistake
    packet_filter::join_exempt_group()?;
    let _lock = lock()?;
    allow_many_connections()?;

    let runtime = Runtime::new()?;
    let result = runtime.block_on(guard(rules));
    runtime.shutdown_background(); // an open alert would hold up a normal shutdown
    result
}

async fn guard(rules: RulesFile) -> io::Result<()> {
    let tcp_v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let tcp_v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await?;
    let quic_v4 = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let quic_v6 = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).await?;
    let ports = Ports {
        tcp_v4: tcp_v4.local_addr()?.port(),
        tcp_v6: tcp_v6.local_addr()?.port(),
        quic_v4: quic_v4.local_addr()?.port(),
        quic_v6: quic_v6.local_addr()?.port(),
    };
    let activity = activity_listener()?;
    fs::create_dir_all(DATA_USE)?;
    fs::set_permissions(DATA_USE, Permissions::from_mode(0o700))?;
    // Closing the Terminal window sends a hangup.
    let mut hangup = signal(SignalKind::hangup())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;

    let mut redirect = PacketFilter::redirect(&ports)?;
    let firewall = Arc::new(Firewall::new(ThisMac, rules, DATA_USE));
    log("started");
    tokio::select! {
        () = firewall.clone().guard(tcp_v4) => {}
        () = firewall.clone().guard(tcp_v6) => {}
        () = firewall.clone().show_activity(activity) => {}
        () = firewall.clone().watch() => {}
        result = refuse_quic(quic_v4) => result?,
        result = refuse_quic(quic_v6) => result?,
        () = redirect.maintain() => {}
        _ = hangup.recv() => {}
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    firewall.save_data_use();
    log("stopped");
    Ok(())
}

/// Only administrators may see which app connects where.
fn activity_listener() -> io::Result<UnixListener> {
    const ADMIN: u32 = 80; // the group of this Mac's administrators
    let _ = fs::remove_file(ACTIVITY_SOCKET); // from the last run
    let listener = UnixListener::bind(ACTIVITY_SOCKET)?;
    chown(ACTIVITY_SOCKET, None, Some(ADMIN))?;
    fs::set_permissions(ACTIVITY_SOCKET, Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// A second copy would take over the redirect, and remove it for both when it stops.
fn lock() -> io::Result<File> {
    let lock = File::create("/var/run/doorman.lock")?;
    lock.try_lock().map_err(|_| io::Error::other("Doorman is already running"))?;
    Ok(lock)
}

/// Each connection takes two file descriptors, and launchd allows 256 by default.
fn allow_many_connections() -> io::Result<()> {
    const OPEN_MAX: u64 = 10240; // from <sys/syslimits.h>
    let limit = libc::rlimit { rlim_cur: OPEN_MAX, rlim_max: libc::RLIM_INFINITY };
    // SAFETY: the limit outlives the call.
    check(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) })
}

/// Goes to the system log, and to the screen when run from Terminal.
fn log(message: &str) {
    let _ = writeln!(io::stdout(), "{message}");
    if let Ok(message) = CString::new(message) {
        // SAFETY: both strings end with a zero byte, and the format takes one string.
        unsafe { libc::syslog(libc::LOG_NOTICE, c"%s".as_ptr(), message.as_ptr()) };
    }
}

/// Turns a C function's -1 into the error it set.
fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
