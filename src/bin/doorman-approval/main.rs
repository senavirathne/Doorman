//! Asks an administrator at the screen to approve a change, with a fingerprint or the password.
//!
//! macOS asks only for a program in the session of a user, and the firewall has none. So it starts this one there, as
//! root, with the number of the user. This becomes that user at once, reads the question from its input, and writes the
//! answer to its output. Windows needs such a program too.

#![cfg_attr(windows, windows_subsystem = "windows")] // so it has no black window

#[cfg(target_os = "macos")]
mod ask;
#[cfg(target_os = "macos")]
mod list;
#[cfg(target_os = "macos")]
mod password;
#[cfg(target_os = "macos")]
mod user;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    ask::ask()
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows::ask()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {}
