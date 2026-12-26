use std::collections::{BTreeSet, HashSet};
use std::ffi::{CStr, c_int, c_void};
use std::io;
use std::iter;
use std::mem;
use std::net::SocketAddr;
use std::ptr;
use std::str;

use doorman::{AppPath, Flow, OlderConnection, Origin, Server, Signer, Socket, Unverified, script_of, sender, sockets};

use super::{check, read_table, signature};

const TCP_SOCKETS: &CStr = c"net.inet.tcp.pcblist_n";
const UDP_SOCKETS: &CStr = c"net.inet.udp.pcblist_n";
/// Stands for connections that macOS itself makes, such as those to a mounted network drive.
const KERNEL: &str = "/System/Library/Kernels/kernel";

/// Finds the app by its end of the connection. Its socket still has the address the app asked for. None if nobody has the
/// connection any more: some apps try several ways at once and give up on all but one, and some programs quit at once.
pub fn origin(app_end: SocketAddr) -> io::Result<Option<Origin>> {
    let sockets = sockets(&socket_table(TCP_SOCKETS)?);
    let is_app_end = |socket: &&Socket| socket.local == app_end && !socket.remote.ip().is_unspecified();
    let found: Vec<&Socket> = sockets.iter().filter(is_app_end).collect();
    let [socket] = found[..] else {
        let same_port: Vec<&Socket> = sockets.iter().filter(|socket| socket.local.port() == app_end.port()).collect();
        if same_port.is_empty() {
            return Ok(None);
        }
        return Err(io::Error::other(format!("not one socket, found {same_port:?}")));
    };
    let Socket { remote, process, .. } = *socket;
    // The first came straight to Doorman's port, and the second would go in circles.
    if remote.ip().is_loopback() || process == std::process::id().cast_signed() {
        return Err(io::Error::other("the packet filter didn't redirect it"));
    }
    let (process, app) = match owner(socket) {
        Ok(owner) => owner,
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => return Ok(None),
        Err(error) => {
            return Err(io::Error::other(format!("{error}, found process {process}, which wants {remote}")));
        }
    };
    Ok(Some(Origin { app, started_by: started_by(process), processes: lineage(process).collect(), address: remote }))
}

/// Who has signed the app. If it has quit meanwhile, a failed check says nothing about it, and neither does another program
/// with the number of its process.
pub fn signer(Origin { app, processes, .. }: &Origin) -> Signer {
    let Some(&process) = processes.first() else { return Unverified::Quit.into() };
    let signer = if process == 0 { Signer::Apple } else { signature::signer(process) };
    let still_runs = || program(process).is_ok_and(|program| program == *app);
    if signer.is_verified() || still_runs() { signer } else { Unverified::Quit.into() }
}

/// The program that accepts connections at one of this Mac's own addresses.
pub fn server_at(address: SocketAddr) -> Option<Server> {
    let sockets = sockets(&socket_table(TCP_SOCKETS).ok()?);
    let is_there = |socket: &&Socket| {
        let is_open = socket.remote.ip().is_unspecified() && socket.remote.port() == 0;
        let is_reachable = socket.local.ip().is_unspecified() || socket.local.ip() == address.ip();
        is_open && is_reachable && socket.local.port() == address.port()
    };
    owner(sockets.iter().find(is_there)?).map(|(process, app)| Server { process, app }).ok()
}

/// The app that sends a flow. None if its socket is closed already.
pub fn app_of(flow: &Flow) -> Option<AppPath> {
    let sockets = sockets(&socket_table(UDP_SOCKETS).ok()?);
    owner(sender(&sockets, flow.local, flow.remote)?).map(|(_, app)| app).ok()
}

/// The ports that an app has open for UDP, wherever it sends to.
pub fn udp_ports(app: &AppPath) -> io::Result<BTreeSet<u16>> {
    let sockets = sockets(&socket_table(UDP_SOCKETS)?);
    let is_of_app = |socket: &&Socket| owner(socket).is_ok_and(|(_, owner)| owner == *app);
    Ok(sockets.iter().filter(is_of_app).map(|socket| socket.local.port()).collect())
}

/// The connections that apps have opened while Doorman wasn't running. `known` reads those that pf has sent to Doorman.
pub fn older_connections(
    known: impl FnOnce() -> io::Result<HashSet<(SocketAddr, SocketAddr)>>,
) -> io::Result<Vec<OlderConnection>> {
    let sockets = sockets(&socket_table(TCP_SOCKETS)?); // first, because pf knows a new one before it is open
    let known = known()?;
    let older = doorman::older_connections(&sockets, &known);
    let is_from_others = |socket: &&Socket| socket.process != std::process::id().cast_signed();
    let with_app = |socket: &Socket| {
        let (_, app) = owner(socket).ok()?;
        Some(OlderConnection { app, local: socket.local, remote: socket.remote })
    };
    Ok(older.filter(is_from_others).filter_map(with_app).collect())
}

/// The process that uses a socket and its program, or those that it acts for.
fn owner(socket: &Socket) -> io::Result<(i32, AppPath)> {
    let app = socket.acting_for.and_then(|app| Some((app, program(app).ok()?)));
    app.map_or_else(|| Ok((socket.process, program(socket.process)?)), Ok)
}

/// The scripts and programs that led to a process, the nearest first.
pub fn started_by(process: i32) -> String {
    let name = |process| {
        let program = program(process).ok()?;
        Some(script(process).map_or(program.to_string(), |script| format!("{script} ({program})")))
    };
    script(process).into_iter().chain(lineage(process).skip(1).map_while(name)).collect::<Vec<_>>().join(" < ")
}

/// A process and those that led to it, the nearest first. Ends at launchd, with which macOS starts everything else.
fn lineage(process: i32) -> impl Iterator<Item = i32> {
    const LIMIT: usize = 8;
    iter::successors(Some(process), |&process| parent(process).filter(|&parent| parent > 1)).take(LIMIT)
}

/// The program itself, unless it is the `doorman` command, and what led to it.
pub fn with_origin(process: i32) -> String {
    const COMMAND: &str = "/Library/PrivilegedHelperTools/doorman";
    let started_by = started_by(process);
    // A script says more than the shell that runs it, and is there already.
    let program = program(process).ok().filter(|program| program.as_str() != COMMAND && script(process).is_none());
    let program = program.map(|program| program.to_string());
    [program, Some(started_by)].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" < ")
}

/// Whether any process runs one of the app's programs.
pub fn is_running(app: &AppPath) -> bool {
    all_processes().into_iter().any(|process| program(process).is_ok_and(|program| app.contains(&program)))
}

fn all_processes() -> Vec<i32> {
    // SAFETY: without a buffer, the call only returns how many there are.
    let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
    let mut processes = vec![0i32; 2 * count.max(0) as usize]; // more may start before the next call
    let size = size_of_val(processes.as_slice()) as c_int;
    // SAFETY: the buffer has the stated size.
    let count = unsafe { libc::proc_listallpids(processes.as_mut_ptr().cast(), size) };
    processes.truncate(count.max(0) as usize);
    processes
}

fn parent(process: i32) -> Option<i32> {
    const SIZE: c_int = size_of::<libc::proc_bsdinfo>() as c_int;
    // SAFETY: the buffer has the stated size, and all zeros are valid in it.
    let (info, length) = unsafe {
        let mut info: libc::proc_bsdinfo = mem::zeroed();
        let length = libc::proc_pidinfo(process, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), SIZE);
        (info, length)
    };
    (length == SIZE).then_some(info.pbi_ppid.cast_signed())
}

/// The script that the process runs, if it is a shell or another interpreter.
fn script(process: i32) -> Option<String> {
    const ARG_MAX: usize = 1 << 20; // from <sys/syslimits.h>. With less room, the kernel gives the wrong end.
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, process];
    let mut arguments = vec![0u8; ARG_MAX];
    let mut length = arguments.len();
    let buffer = arguments.as_mut_ptr().cast();
    // SAFETY: the name and the buffer have the stated lengths.
    check(unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer, &mut length, ptr::null_mut(), 0) }).ok()?;
    script_of(&arguments[..length])
}

fn socket_table(name: &CStr) -> io::Result<Vec<u8>> {
    read_table(|buffer, length| {
        // SAFETY: the buffer has the length that `length` holds.
        unsafe { libc::sysctlbyname(name.as_ptr(), buffer, length, ptr::null_mut(), 0) }
    })
}

fn program(process: i32) -> io::Result<AppPath> {
    if process == 0 {
        return Ok(KERNEL.parse().expect("a valid path"));
    }
    // SAFETY: the buffer has the stated length.
    let path = read_path(|buffer, length| unsafe { libc::proc_pidpath(process, buffer, length) });
    // That fails when the file is gone, as an update can delete it while the program runs. The program is
    // also the first file in its own memory, which keeps the path.
    path.or_else(|error| {
        // SAFETY: the buffer has the stated length.
        let path = read_path(|buffer, length| unsafe { libc::proc_regionfilename(process, 0, buffer, length) });
        path.map_err(|_| error)
    })
}

/// Reads a path with one of the kernel's functions, which return its length, or 0 after an error.
fn read_path(read: impl FnOnce(*mut c_void, u32) -> c_int) -> io::Result<AppPath> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = read(path.as_mut_ptr().cast(), path.len() as u32);
    if length <= 0 {
        return Err(io::Error::last_os_error());
    }
    let path = str::from_utf8(&path[..length as usize]).map_err(|_| io::ErrorKind::InvalidFilename)?;
    Ok(path.parse().map_err(|_| io::ErrorKind::InvalidFilename)?)
}
