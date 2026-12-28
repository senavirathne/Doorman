//! Which app has a connection.

use std::ffi::c_void;
use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
    MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use super::check;
use crate::packet::{Ends, Protocol};

/// The program that has this end of a connection. None if Windows doesn't say, or if it is gone.
pub fn app_with(protocol: Protocol, ends: Ends) -> Option<String> {
    owner(protocol, ends).unwrap_or_default().and_then(path_of)
}

/// None if nobody has the connection any more.
fn owner(protocol: Protocol, ends: Ends) -> io::Result<Option<u32>> {
    match protocol {
        Protocol::Tcp => owner_of_connection(ends),
        Protocol::Udp => owner_of_port(ends.source),
    }
}

/// None if the process is gone. Windows' own kernel isn't a file, and has only a name.
fn path_of(process: u32) -> Option<String> {
    const KERNEL: u32 = 4;
    if process == KERNEL {
        return Some("System".to_string());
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
        is_known.then(|| String::from_utf16_lossy(&name[..length as usize]))
    }
}

fn owner_of_connection(ends: Ends) -> io::Result<Option<u32>> {
    let port = |port: u32| u16::from_be(port as u16);
    if ends.source.is_ipv4() {
        let rows = tcp_table::<MIB_TCPROW_OWNER_PID>(AF_INET)?;
        let server = |row: &MIB_TCPROW_OWNER_PID| {
            SocketAddr::new(IpAddr::V4(u32::from_be(row.dwRemoteAddr).into()), port(row.dwRemotePort))
        };
        let row =
            rows.iter().find(|row| port(row.dwLocalPort) == ends.source.port() && server(row) == ends.destination);
        return Ok(row.map(|row| row.dwOwningPid));
    }
    let rows = tcp_table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)?;
    let server =
        |row: &MIB_TCP6ROW_OWNER_PID| SocketAddr::new(IpAddr::V6(row.ucRemoteAddr.into()), port(row.dwRemotePort));
    let row = rows.iter().find(|row| port(row.dwLocalPort) == ends.source.port() && server(row) == ends.destination);
    Ok(row.map(|row| row.dwOwningPid))
}

/// UDP has no connections: a socket can send to anyone. One for IPv6 can also be for IPv4.
fn owner_of_port(app: SocketAddr) -> io::Result<Option<u32>> {
    let port = |port: u32| u16::from_be(port as u16);
    let v4 = || -> io::Result<Option<u32>> {
        let rows = udp_table::<MIB_UDPROW_OWNER_PID>(AF_INET)?;
        Ok(rows.iter().find(|row| port(row.dwLocalPort) == app.port()).map(|row| row.dwOwningPid))
    };
    let v6 = || -> io::Result<Option<u32>> {
        let rows = udp_table::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)?;
        Ok(rows.iter().find(|row| port(row.dwLocalPort) == app.port()).map(|row| row.dwOwningPid))
    };
    if app.is_ipv4() { Ok(v4()?.or(v6()?)) } else { v6() }
}

fn tcp_table<Row: Copy>(family: u16) -> io::Result<Vec<Row>> {
    // SAFETY: the buffer is as long as it says.
    table(|buffer, length| unsafe { GetExtendedTcpTable(buffer, length, 0, family.into(), TCP_TABLE_OWNER_PID_ALL, 0) })
}

fn udp_table<Row: Copy>(family: u16) -> io::Result<Vec<Row>> {
    // SAFETY: the buffer is as long as it says.
    table(|buffer, length| unsafe { GetExtendedUdpTable(buffer, length, 0, family.into(), UDP_TABLE_OWNER_PID, 0) })
}

/// Reads a table: the number of its rows, and then the rows.
fn table<Row: Copy>(read: impl Fn(*mut c_void, *mut u32) -> u32) -> io::Result<Vec<Row>> {
    let mut length = 32 << 10;
    loop {
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        length = (buffer.len() * 8) as u32;
        match read(buffer.as_mut_ptr().cast(), &mut length) {
            ERROR_INSUFFICIENT_BUFFER => length += 4 << 10, // more connections can come in the meantime
            result => {
                check(result)?;
                // SAFETY: Windows has filled the buffer with a table of these rows.
                return Ok(unsafe {
                    let count = ptr::read(buffer.as_ptr().cast::<u32>()) as usize;
                    let start = buffer.as_ptr().cast::<u8>().add(mem::size_of::<u32>().max(mem::align_of::<Row>()));
                    slice::from_raw_parts(start.cast::<Row>(), count).to_vec()
                });
            }
        }
    }
}
