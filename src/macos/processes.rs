use std::ffi::CStr;
use std::io;
use std::net::SocketAddr;
use std::ptr;
use std::str;

use doorman::{AppPath, Origin, sockets};

use super::check;

const SOCKET_TABLE: &CStr = c"net.inet.tcp.pcblist_n";
/// Stands for connections that macOS itself makes, such as those to a mounted network drive.
const KERNEL: &str = "/System/Library/Kernels/kernel";

/// Finds the app by its end of the connection. Its socket still has the address the app asked for.
pub fn origin(app_end: SocketAddr) -> Option<Origin> {
    let sockets = sockets(&socket_table().ok()?);
    let mut found = sockets.iter().filter(|socket| socket.local == app_end && !socket.remote.ip().is_unspecified());
    let (Some(socket), None) = (found.next(), found.next()) else { return None };
    // pf redirects neither of these. The first came straight to Doorman's port, and the second would go in circles.
    if socket.remote.ip().is_loopback() || socket.process == std::process::id().cast_signed() {
        return None;
    }
    let app = socket.acting_for.and_then(program).or_else(|| program(socket.process))?;
    Some(Origin { app, address: socket.remote })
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

fn program(process: i32) -> Option<AppPath> {
    if process == 0 {
        return KERNEL.parse().ok();
    }
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer has the stated length.
    let length = unsafe { libc::proc_pidpath(process, path.as_mut_ptr().cast(), path.len() as u32) };
    str::from_utf8(path.get(..usize::try_from(length).ok()?)?).ok()?.parse().ok()
}
