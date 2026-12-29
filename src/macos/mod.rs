//! The firewall on macOS: pf redirects new connections here, the kernel says which app made them, and
//! an alert asks about the ones no rule covers.

mod address_changes;
mod administrator;
mod alert;
mod approval;
mod blocklists;
mod curl;
mod launchd;
mod networks;
mod own_app;
mod packet_filter;
mod pages;
mod processes;
mod signature;
mod tls;
mod uninstall;

pub use administrator::ask_administrator;
pub use launchd::{quit, start};
pub use uninstall::uninstall;

use std::collections::BTreeSet;
use std::ffi::{CString, c_int, c_void};
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::os::fd::AsFd;
use std::os::unix::fs::{PermissionsExt, chown};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::{mem, panic, ptr};

use doorman::{
    ACTIVITY_SOCKET, Action, Answer, AppPath, Connection, Countries, Country, Download, Firewall, Flow, Hostname,
    ListAddress, LocalClient, LocalListener, Moment, NotChanged, OlderConnection, Origin, Problems, Profiles, Question,
    Router, RulesFile, Server, Signer, System, WayOut, connect_from, countries_path, problems_path, refuse_quic,
    usual_source, without_details,
};
use packet_filter::{PacketFilter, Ports};
use tokio::io::DuplexStream;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

/// The data use and the log of connections go here.
const RECORDS: &str = "/var/db/doorman";

struct ThisMac;

impl System for ThisMac {
    async fn connect(&self, from: Option<IpAddr>, to: SocketAddr) -> io::Result<TcpStream> {
        connect_from(from, to).await
    }

    fn network(&self, from: Option<IpAddr>, to: SocketAddr) -> Option<String> {
        networks::interface(from.or_else(|| usual_source(to))?)
    }

    fn signer(&self, origin: &Origin) -> Signer {
        processes::signer(origin)
    }

    fn ask(
        &self,
        connection: &Connection,
        origin: &Origin,
        signer: &Signer,
        is_settled: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        alert::ask(connection, origin, signer, is_settled)
    }

    fn ask_about_signer(&self, app: &AppPath, before: &Signer, now: &Signer) -> Option<Action> {
        alert::ask_about_signer(app, before, now)
    }

    fn approve(&self, user: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged> {
        approval::approve(user, question, is_over)
    }

    fn quit(&self) -> io::Result<()> {
        launchd::quit()
    }

    fn uninstall(&self, everything: bool) -> io::Result<()> {
        uninstall::uninstall_later(everything)
    }

    fn is_app_gone(&self) -> bool {
        uninstall::is_app_gone()
    }

    fn tell(&self, title: &str, text: &str, is_over: Box<dyn Fn() -> bool + Send>) {
        alert::tell(title, text, is_over);
    }

    fn log(&self, message: &str) {
        log(message);
    }

    fn log_problem(&self, problem: &str, details: &str) {
        log_problem(problem, details);
    }

    fn now(&self) -> Moment {
        Moment::now()
    }

    fn free_space(&self) -> io::Result<u64> {
        let folder = CString::new(RECORDS)?;
        // SAFETY: the path and the result outlive the call, and all zeros are a valid `statfs`.
        let disk = unsafe {
            let mut disk: libc::statfs = mem::zeroed();
            if libc::statfs(folder.as_ptr(), &mut disk) != 0 {
                return Err(io::Error::last_os_error());
            }
            disk
        };
        Ok(disk.f_bavail * u64::from(disk.f_bsize))
    }

    fn routers(&self) -> Vec<Router> {
        networks::routers()
    }

    fn way_out(&self) -> Option<WayOut> {
        networks::way_out()
    }

    fn own_app(&self, client: &LocalClient) -> Option<[u32; 8]> {
        own_app::token(client.as_fd())
    }

    fn is_running(&self, app: &AppPath) -> bool {
        processes::is_running(app)
    }

    fn started_by(&self, client: &LocalClient) -> String {
        own_app::process(client.as_fd()).map(processes::with_origin).unwrap_or_default()
    }

    fn download(&self, address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
        blocklists::download(address, known)
    }

    fn addresses(&self, host: &Hostname) -> io::Result<Vec<IpAddr>> {
        Ok((host.as_str(), 0).to_socket_addrs()?.map(|address| address.ip()).collect())
    }

    fn is_own_address(&self, address: IpAddr) -> bool {
        networks::interface(address).is_some()
    }

    fn page(&self, address: &str) -> io::Result<Vec<u8>> {
        pages::download(address)
    }

    fn flows(&self) -> io::Result<Vec<Flow>> {
        packet_filter::flows()
    }

    fn app_of(&self, flow: &Flow) -> Option<AppPath> {
        processes::app_of(flow)
    }

    fn server_at(&self, address: SocketAddr) -> Option<Server> {
        processes::server_at(address)
    }

    /// Reads the table when someone needs it for the first time.
    fn country(&self, address: IpAddr) -> Option<Country> {
        static TABLE: OnceLock<Countries> = OnceLock::new();
        TABLE.get_or_init(|| Countries::load(countries_path()).unwrap_or_default()).find(address)
    }

    async fn connect_tls(&self, address: SocketAddr, name: String) -> io::Result<DuplexStream> {
        tls::connect(address, &name).await
    }

    fn udp_ports(&self, app: &AppPath) -> io::Result<BTreeSet<u16>> {
        processes::udp_ports(app)
    }

    fn older_connections(&self) -> io::Result<Vec<OlderConnection>> {
        processes::older_connections(packet_filter::connections)
    }
}

/// Runs until launchd or Control-C stops it.
pub fn run(rules: RulesFile) -> io::Result<()> {
    // A mistake in the code ends one of many tasks, and the others go on. So nobody would hear of it.
    panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        log_problem(&format!("a mistake in the code, at {place}"), &panic.to_string());
    }));
    run_firewall(rules).inspect_err(|error| {
        let (problem, details) = without_details(error);
        log_problem(&format!("can't go on: {problem}"), &details);
    })
}

fn run_firewall(rules: RulesFile) -> io::Result<()> {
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
    let requests = request_listener()?;
    fs::create_dir_all(RECORDS)?;
    fs::set_permissions(RECORDS, Permissions::from_mode(0o700))?;
    if mac_has_restarted()? {
        Profiles::new(rules.path()).end_rules_until_restart()?;
    }
    // Closing the Terminal window sends a hangup.
    let mut hangup = signal(SignalKind::hangup())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;

    let firewall = Arc::new(Firewall::new(ThisMac, rules, RECORDS));
    let switch = firewall.switch();
    // Only while a profile is in use. Without one, it is as if Doorman weren't there.
    let redirect = |is_on: bool| is_on.then(|| PacketFilter::redirect(ports, firewall.stopped())).transpose();
    let filter = redirect(*switch.borrow())?;
    log("started");
    tokio::spawn(firewall.clone().follow_app());
    tokio::select! {
        () = firewall.clone().guard(tcp_v4, processes::origin) => {}
        () = firewall.clone().guard(tcp_v6, processes::origin) => {}
        () = firewall.clone().answer_requests(requests) => {}
        () = firewall.clone().watch() => {}
        () = firewall.clone().watch_flows() => {}
        () = firewall.clone().keep_blocklists() => {}
        result = refuse_quic(quic_v4) => result?,
        result = refuse_quic(quic_v6) => result?,
        result = maintain(filter, redirect, switch) => result?,
        _ = hangup.recv() => {}
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    firewall.save();
    log("stopped");
    Ok(())
}

/// Never ends. Follows the switch.
async fn maintain(
    mut filter: Option<PacketFilter>,
    redirect: impl Fn(bool) -> io::Result<Option<PacketFilter>>,
    mut switch: watch::Receiver<bool>,
) -> io::Result<()> {
    loop {
        match &mut filter {
            Some(filter) => tokio::select! {
                () = filter.maintain() => {}
                _ = switch.wait_for(|is_on| !is_on) => {}
            },
            None => drop(switch.wait_for(|is_on| *is_on).await),
        }
        drop(filter.take()); // first, because it would take the rules of the next one with it
        filter = redirect(*switch.borrow())?;
    }
}

/// Whether the Mac has restarted since Doorman's last run. The kernel has a new ID each time.
fn mac_has_restarted() -> io::Result<bool> {
    let current = read_table(|buffer, length| {
        // SAFETY: the buffer has the length that `length` holds.
        unsafe { libc::sysctlbyname(c"kern.bootsessionuuid".as_ptr(), buffer, length, ptr::null_mut(), 0) }
    })?;
    let file = Path::new(RECORDS).join("boot");
    let last = fs::read(&file).ok();
    fs::write(file, &current)?;
    Ok(last != Some(current))
}

/// Only administrators may see which app connects where.
fn request_listener() -> io::Result<LocalListener> {
    let listener = LocalListener::bind(ACTIVITY_SOCKET)?;
    let_administrators(ACTIVITY_SOCKET, 0o660)?;
    Ok(listener)
}

/// Gives a file to the group of this Mac's administrators, with these rights.
fn let_administrators(file: impl AsRef<Path>, rights: u32) -> io::Result<()> {
    const ADMIN: u32 = 80;
    chown(&file, None, Some(ADMIN))?;
    fs::set_permissions(file, Permissions::from_mode(rights))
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

/// For what shouldn't happen. A report of a problem has the latest of it, without the details.
fn log_problem(problem: &str, details: &str) {
    static TURN: Mutex<()> = Mutex::new(());
    log(&if details.is_empty() { problem.to_string() } else { format!("{problem} ({details})") });
    let _turn = TURN.lock();
    // The firewall goes on, whatever becomes of this.
    let file = problems_path();
    let _ = Problems::new(&file).add(Moment::now(), problem).and_then(|()| let_administrators(&file, 0o640));
}

/// Those that say something about this Mac.
pub fn own_addresses() -> Vec<IpAddr> {
    let addresses = networks::own_addresses().into_iter().map(|own| own.address);
    addresses.filter(|address| !address.is_loopback()).collect()
}

/// Reads one of the kernel's tables. Without a buffer, the function only sets the length.
fn read_table(read: impl Fn(*mut c_void, &mut usize) -> c_int) -> io::Result<Vec<u8>> {
    let mut length = 0;
    check(read(ptr::null_mut(), &mut length))?;
    length *= 2; // the table may grow before the next call
    let mut table = vec![0u8; length];
    check(read(table.as_mut_ptr().cast(), &mut length))?;
    table.truncate(length);
    Ok(table)
}

/// Turns a C function's -1 into the error it set.
fn check(result: c_int) -> io::Result<()> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
