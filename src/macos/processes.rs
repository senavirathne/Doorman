use std::ffi::{CStr, c_int, c_void};
use std::io;
use std::net::SocketAddr;
use std::ptr;
use std::str;

use doorman::{AppPath, Origin, Socket, sockets};

use super::check;

const SOCKET_TABLE: &CStr = c"net.inet.tcp.pcblist_n";
/// Stands for connections that macOS itself makes, such as those to a mounted network drive.
const KERNEL: &str = "/System/Library/Kernels/kernel";

/// Finds the app by its end of the connection. Its socket still has the address the app asked for.
pub fn origin(app_end: SocketAddr) -> io::Result<Origin> {
    let sockets = sockets(&socket_table()?);
    let is_app_end = |socket: &&Socket| socket.local == app_end && !socket.remote.ip().is_unspecified();
    let found: Vec<&Socket> = sockets.iter().filter(is_app_end).collect();
    let [&Socket { remote, process, acting_for, .. }] = found[..] else {
        let same_port: Vec<&Socket> = sockets.iter().filter(|socket| socket.local.port() == app_end.port()).collect();
        return Err(io::Error::other(format!("not one socket among {same_port:?}")));
    };
    // The first came straight to Doorman's port, and the second would go in circles.
    if remote.ip().is_loopback() || process == std::process::id().cast_signed() {
        return Err(io::Error::other("the packet filter didn't redirect it"));
    }
    let app = match acting_for.map(program) {
        Some(Ok(app)) => app,
        _ => {
            program(process).map_err(|error| io::Error::other(format!("process {process} wants {remote}: {error}")))?
        }
    };
    Ok(Origin { app, address: remote })
}

fn socket_table() -> io::Result<Vec<u8>> {
    let mut length = 0;
    // SAFETY: without a buffer, the call only sets the length.
    check(unsafe { libc::sysctlbyname(SOCKET_TABLE.as_ptr(), ptr::null_mut(), &mut length, ptr::null_mut(), 0) })?;
    length *= 2; // more sockets may open before the next call
    let mut table = vec![0u8; length];
    let buffer = table.as_mut_ptr().cast();
    // SAFETY: the buffer has the stated length.
    check(unsafe { libc::sysctlbyname(SOCKET_TABLE.as_ptr(), buffer, &mut length, ptr::null_mut(), 0) })?;
    table.truncate(length);
    Ok(table)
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
