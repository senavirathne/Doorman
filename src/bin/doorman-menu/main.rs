//! Doorman's icon in the menu bar. Its menu lists the latest connections and switches between profiles, and
//! its window edits them.
//!
//! launchd starts it when a user logs in. It has no more rights than the user. On Windows, the icon is beside the clock.

#![cfg_attr(windows, windows_subsystem = "windows")] // so it has no black window

#[cfg(target_os = "macos")]
mod administrator;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod news;
#[cfg(windows)]
mod pc;
#[cfg(target_os = "macos")]
mod pinned;
#[cfg(target_os = "macos")]
mod waiting;
#[cfg(target_os = "macos")]
mod window;

fn main() {
    #[cfg(target_os = "macos")]
    menu::run();
    #[cfg(windows)]
    pc::run();
}
