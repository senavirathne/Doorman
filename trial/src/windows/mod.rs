//! What Windows has for this.

mod apps;
mod calls;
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

use std::io;

pub use network::named as adapter_named;

/// Text the way that Windows takes it.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// For the functions that return an error's number.
fn check(number: u32) -> io::Result<()> {
    if number == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(number as i32)) }
}
