use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::{io, iter, ptr};

use doorman::{Router, WayOut, usual_source};

use super::read_table;

/// The routers that connect this Mac to the internet. None if the kernel doesn't tell.
pub fn routers() -> Vec<Router> {
    table().map(|table| doorman::routers(&table)).unwrap_or_default()
}

/// None without a network, or if the kernel doesn't tell.
pub fn way_out() -> Option<WayOut> {
    doorman::way_out(&table().ok()?)
}

/// The interface that leads to an address. This sends nothing. None if there is no way.
pub fn interface_to(address: IpAddr) -> Option<String> {
    interface(usual_source((address, 443).into())?)
}

/// The interface that has this own address, such as `en0`.
pub fn interface(own_address: IpAddr) -> Option<String> {
    let mut first = ptr::null_mut();
    // SAFETY: this makes a list, which `freeifaddrs` below frees.
    if unsafe { libc::getifaddrs(&raw mut first) } != 0 {
        return None;
    }
    // SAFETY: each entry leads to the next one, and the last one to null.
    let mut entries = iter::successors(unsafe { first.as_ref() }, |entry| unsafe { entry.ifa_next.as_ref() });
    // SAFETY: the addresses and the names are part of the list.
    let found = entries.find(|entry| unsafe { address(entry.ifa_addr) } == Some(own_address));
    let name = found.map(|entry| unsafe { CStr::from_ptr(entry.ifa_name) }.to_string_lossy().into_owned());
    // SAFETY: nothing uses the list any more.
    unsafe { libc::freeifaddrs(first) };
    name
}

/// # Safety
/// It must be null, or an address of the kind that it says.
unsafe fn address(address: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: the caller guarantees it.
    unsafe {
        match i32::from(address.as_ref()?.sa_family) {
            libc::AF_INET => {
                let address = address.cast::<libc::sockaddr_in>().read_unaligned();
                Some(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)).into())
            }
            libc::AF_INET6 => {
                let address = address.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(Ipv6Addr::from(address.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

fn table() -> io::Result<Vec<u8>> {
    let name = [libc::CTL_NET, libc::PF_ROUTE, 0, libc::AF_INET, libc::NET_RT_DUMP, 0];
    read_table(|buffer, length| {
        // SAFETY: the name has the stated length, and the buffer has the one that `length` holds.
        unsafe { libc::sysctl(name.as_ptr().cast_mut(), name.len() as u32, buffer, length, ptr::null_mut(), 0) }
    })
}
