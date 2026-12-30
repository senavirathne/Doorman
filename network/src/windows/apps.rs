//! Which app has a connection.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::io;
use std::mem;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process;
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_SYN_SENT, MIB_TCP_STATE_TIME_WAIT, MIB_TCP6ROW_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use super::check;
use crate::packet::{Ends, Protocol};

/// A running program.
#[derive(Clone, Debug)]
pub struct Program {
    pub process: u32,
    /// Such as `C:\Windows\System32\curl.exe`.
    pub path: String,
}

impl Program {
    pub fn is_doorman(&self) -> bool {
        self.process == process::id()
    }
}

/// One look at the sockets of this PC. Windows doesn't tell about a single one, and with thousands of them, its answer takes
/// milliseconds. So one look is for all that wait for an answer.
#[derive(Default)]
pub struct Look {
    /// TCP and UDP, each for IPv4 and IPv6. Doorman only reads what it needs.
    tables: [[OnceCell<Vec<Socket>>; 2]; 2],
    /// The programs of processes that it has already asked for.
    paths: RefCell<HashMap<u32, Option<String>>>,
}

struct Socket {
    local: SocketAddr,
    /// UDP has no connections: a socket can send to anyone.
    server: Option<SocketAddr>,
    process: u32,
    /// Whether it is a TCP connection that can carry data.
    is_open: bool,
}

impl Look {
    /// The program that has this end of a connection. None if Windows doesn't say, or if it is gone.
    pub fn program_with(&self, protocol: Protocol, ends: Ends) -> Option<Program> {
        self.socket(protocol, ends).and_then(|socket| self.program(socket.process))
    }

    /// The program that waits for this TCP connection. If there is none, then Windows passes the connection on for a virtual
    /// machine, a container or WSL.
    pub fn opener(&self, ends: Ends) -> Option<Program> {
        let for_others = || Program { process: 0, path: Program::FOR_VIRTUAL_MACHINES.to_string() };
        self.socket(Protocol::Tcp, ends).map_or_else(|| Some(for_others()), |socket| self.program(socket.process))
    }

    fn socket(&self, protocol: Protocol, ends: Ends) -> Option<&Socket> {
        let is_ipv6 = ends.source.is_ipv6();
        let server = (protocol == Protocol::Tcp).then_some(ends.destination);
        let find = |is_ipv6| {
            let mut sockets = self.sockets(protocol, is_ipv6).iter();
            sockets.find(|socket| socket.local.port() == ends.source.port() && socket.server == server)
        };
        // For UDP, one for IPv6 can also send over IPv4.
        find(is_ipv6).or_else(|| if protocol == Protocol::Udp { find(true) } else { None })
    }

    /// The connections that apps have opened to others, past Doorman, each with its process. Those that somebody else has
    /// opened to a program here aren't there.
    pub fn connections(&self) -> Vec<(u32, Ends)> {
        let own = process::id();
        let sockets = || [false, true].into_iter().flat_map(|is_ipv6| self.sockets(Protocol::Tcp, is_ipv6));
        let listening: HashSet<u16> = sockets().filter(|it| it.is_listening()).map(|it| it.local.port()).collect();
        let is_from_app = |socket: &&Socket| {
            let stays_here =
                socket.server.is_some_and(|server| server.ip().is_loopback() || server.ip() == socket.local.ip());
            socket.is_open && !stays_here && !listening.contains(&socket.local.port()) && socket.process != own
        };
        let with_process =
            |socket: &Socket| Some((socket.process, Ends { source: socket.local, destination: socket.server? }));
        sockets().filter(is_from_app).filter_map(with_process).collect()
    }

    /// The program that accepts connections at one of this PC's own addresses.
    pub fn server_at(&self, address: SocketAddr) -> Option<Program> {
        // A socket for IPv6 can also accept those over IPv4.
        let sockets = [address.is_ipv6(), true].into_iter().flat_map(|is_ipv6| self.sockets(Protocol::Tcp, is_ipv6));
        let mut on_port = sockets.filter(|socket| socket.is_listening() && socket.local.port() == address.port());
        let server = on_port.find(|it| it.local.ip().is_unspecified() || it.local.ip() == address.ip())?;
        self.program(server.process)
    }

    /// The ports that programs have open for UDP, wherever they send to.
    pub fn udp_ports(&self) -> Vec<(Program, u16)> {
        let sockets = [false, true].into_iter().flat_map(|is_ipv6| self.sockets(Protocol::Udp, is_ipv6));
        sockets.filter_map(|socket| Some((self.program(socket.process)?, socket.local.port()))).collect()
    }

    pub fn program(&self, process: u32) -> Option<Program> {
        let path = self.paths.borrow_mut().entry(process).or_insert_with(|| path_of(process)).clone()?;
        Some(Program { process, path })
    }

    fn sockets(&self, protocol: Protocol, is_ipv6: bool) -> &[Socket] {
        self.tables[usize::from(protocol == Protocol::Udp)][usize::from(is_ipv6)].get_or_init(|| {
            let sockets = match (protocol, is_ipv6) {
                (Protocol::Tcp, false) => tcp_table::<MIB_TCPROW_OWNER_PID>(AF_INET),
                (Protocol::Tcp, true) => tcp_table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6),
                (Protocol::Udp, false) => udp_table::<MIB_UDPROW_OWNER_PID>(AF_INET),
                (Protocol::Udp, true) => udp_table::<MIB_UDP6ROW_OWNER_PID>(AF_INET6),
            };
            sockets.unwrap_or_default()
        })
    }
}

impl Socket {
    fn is_listening(&self) -> bool {
        self.server.is_some_and(|server| server.port() == 0)
    }
}

fn end(address: impl Into<IpAddr>, port: u32) -> SocketAddr {
    SocketAddr::new(address.into(), u16::from_be(port as u16))
}

/// Somebody has asked for it, and at least one side can still send something.
fn is_open(state: u32) -> bool {
    (MIB_TCP_STATE_SYN_SENT as u32..MIB_TCP_STATE_TIME_WAIT as u32).contains(&state)
}

impl From<&MIB_TCPROW_OWNER_PID> for Socket {
    fn from(row: &MIB_TCPROW_OWNER_PID) -> Self {
        let ipv4 = |address: u32| Ipv4Addr::from(u32::from_be(address));
        let server = Some(end(ipv4(row.dwRemoteAddr), row.dwRemotePort));
        let local = end(ipv4(row.dwLocalAddr), row.dwLocalPort);
        Self { local, server, process: row.dwOwningPid, is_open: is_open(row.dwState) }
    }
}

impl From<&MIB_TCP6ROW_OWNER_PID> for Socket {
    fn from(row: &MIB_TCP6ROW_OWNER_PID) -> Self {
        let (local, server) = (end(row.ucLocalAddr, row.dwLocalPort), end(row.ucRemoteAddr, row.dwRemotePort));
        Self { local, server: Some(server), process: row.dwOwningPid, is_open: is_open(row.dwState) }
    }
}

impl From<&MIB_UDPROW_OWNER_PID> for Socket {
    fn from(row: &MIB_UDPROW_OWNER_PID) -> Self {
        let local = end(Ipv4Addr::from(u32::from_be(row.dwLocalAddr)), row.dwLocalPort);
        Self { local, server: None, process: row.dwOwningPid, is_open: false }
    }
}

impl From<&MIB_UDP6ROW_OWNER_PID> for Socket {
    fn from(row: &MIB_UDP6ROW_OWNER_PID) -> Self {
        let local = end(row.ucLocalAddr, row.dwLocalPort);
        Self { local, server: None, process: row.dwOwningPid, is_open: false }
    }
}

impl Program {
    /// The part of Windows that passes on connections of virtual machines, containers and WSL.
    pub const FOR_VIRTUAL_MACHINES: &str = r"C:\Windows\System32\drivers\winnat.sys";

    /// None if the process is gone, or if Windows doesn't say what it runs.
    pub fn of(process: u32) -> Option<Self> {
        path_of(process).map(|path| Self { process, path })
    }
}

/// None if the process is gone.
fn path_of(process: u32) -> Option<String> {
    /// It makes connections itself, such as those to a shared folder.
    const KERNEL: u32 = 4;
    if process == KERNEL {
        return Some(r"C:\Windows\System32\ntoskrnl.exe".to_string());
    }
    // SAFETY: the buffer is as long as it says, and the handle is closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return None;
        }
        let mut name = [0; 1024];
        let mut length = name.len() as u32;
        let is_known = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut length) != 0;
        CloseHandle(handle);
        is_known.then(|| with_long_names(String::from_utf16_lossy(&name[..length as usize])))
    }
}

/// Windows gives each long name a short one too, such as `C:\PROGRA~1`. A program that starts under that is still the same one.
fn with_long_names(path: String) -> String {
    if !path.contains('~') {
        return path;
    }
    let long = fs::canonicalize(&path).ok().and_then(|long| long.into_os_string().into_string().ok());
    let long = long.as_deref().and_then(|long| long.strip_prefix(r"\\?\")); // how Rust begins it
    long.filter(|long| !long.starts_with(r"UNC\")).map_or(path, str::to_string) // on this PC
}

fn tcp_table<Row>(family: u16) -> io::Result<Vec<Socket>>
where
    for<'a> &'a Row: Into<Socket>,
{
    // SAFETY: the buffer is as long as it says.
    table::<Row>(|buffer, length| unsafe {
        GetExtendedTcpTable(buffer, length, 0, family.into(), TCP_TABLE_OWNER_PID_ALL, 0)
    })
}

fn udp_table<Row>(family: u16) -> io::Result<Vec<Socket>>
where
    for<'a> &'a Row: Into<Socket>,
{
    // SAFETY: the buffer is as long as it says.
    table::<Row>(|buffer, length| unsafe {
        GetExtendedUdpTable(buffer, length, 0, family.into(), UDP_TABLE_OWNER_PID, 0)
    })
}

/// Reads a table: the number of its rows, and then the rows.
fn table<Row>(read: impl Fn(*mut c_void, *mut u32) -> u32) -> io::Result<Vec<Socket>>
where
    for<'a> &'a Row: Into<Socket>,
{
    /// The most that was needed until now, so that Windows seldom has to look twice.
    static LENGTH: AtomicU32 = AtomicU32::new(32 << 10);
    let mut length = LENGTH.load(Ordering::Relaxed);
    loop {
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        length = (buffer.len() * 8) as u32;
        match read(buffer.as_mut_ptr().cast(), &mut length) {
            ERROR_INSUFFICIENT_BUFFER => {
                length += length / 4; // more connections can come in the meantime
                LENGTH.fetch_max(length, Ordering::Relaxed);
            }
            result => {
                check(result)?;
                // SAFETY: Windows has filled the buffer with a table of these rows.
                let rows = unsafe {
                    let count = ptr::read(buffer.as_ptr().cast::<u32>()) as usize;
                    let start = buffer.as_ptr().cast::<u8>().add(mem::size_of::<u32>().max(mem::align_of::<Row>()));
                    slice::from_raw_parts(start.cast::<Row>(), count)
                };
                return Ok(rows.iter().map(Into::into).collect());
            }
        }
    }
}
