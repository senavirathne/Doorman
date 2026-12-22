//! Doorman's icon in the menu bar. Its menu lists the latest connections, and can add a rule about each.
//!
//! launchd starts it when a user logs in. It has no more rights than the user.

#[cfg(target_os = "macos")]
mod menu;

fn main() {
    #[cfg(target_os = "macos")]
    menu::run();
}
