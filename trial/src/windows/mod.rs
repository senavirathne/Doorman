//! What Windows has for this.

mod apps;
mod calls;
pub mod contained;
mod copies;
pub mod filter;
mod guard;
mod names;
mod network;
mod pings;
mod profiles;
mod relay;
pub mod run;
pub mod service;
mod ways;
mod wintun;
pub mod world;

use std::{io, slice};

pub use network::named as adapter_named;

/// Text the way that Windows takes it.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The other way round. Nothing (null) is an empty text.
///
/// # Safety
/// The text has to be there, and end with a 0.
unsafe fn text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: as the caller says.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}

/// For the functions that return an error's number.
fn check(number: u32) -> io::Result<()> {
    if number == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(number as i32)) }
}
