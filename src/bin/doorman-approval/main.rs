//! Asks an administrator at the screen to approve a change, with a fingerprint or the password.
//!
//! macOS asks only for a program in the session of a user, and the firewall has none. So it starts this one there, as
//! root, with the number of the user. This becomes that user at once, reads the question from its input, and writes the
//! answer to its output.

#[cfg(target_os = "macos")]
mod ask;
#[cfg(target_os = "macos")]
mod list;
#[cfg(target_os = "macos")]
mod password;
#[cfg(target_os = "macos")]
mod user;

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    ask::ask()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
