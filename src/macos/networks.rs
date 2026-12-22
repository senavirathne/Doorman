use std::ptr;

use doorman::Router;

use super::read_table;

/// The routers that connect this Mac to the internet. None if the kernel doesn't tell.
pub fn routers() -> Vec<Router> {
    let name = [libc::CTL_NET, libc::PF_ROUTE, 0, libc::AF_INET, libc::NET_RT_DUMP, 0];
    let table = read_table(|buffer, length| {
        // SAFETY: the name has the stated length, and the buffer has the one that `length` holds.
        unsafe { libc::sysctl(name.as_ptr().cast_mut(), name.len() as u32, buffer, length, ptr::null_mut(), 0) }
    });
    table.map(|table| doorman::routers(&table)).unwrap_or_default()
}
