//! Asks an administrator at the screen to approve a change, with a fingerprint or the password.
//!
//! macOS asks only for a program in the session of a user, and the firewall has none. So it starts this one there, as
//! root, with the number of the user. This becomes that user at once, and reads the question from its input. The exit
//! code is the answer: 0 is a yes, 1 a no, and anything else means that macOS couldn't ask.

#[cfg(target_os = "macos")]
mod ask;
#[cfg(target_os = "macos")]
mod list;
#[cfg(target_os = "macos")]
mod password;
#[cfg(target_os = "macos")]
mod user;

use std::process::ExitCode;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    match ask::ask() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(ask::NO),
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(2)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
