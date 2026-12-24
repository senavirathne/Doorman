//! launchd runs the firewall and the door in the menu bar. It starts both with the Mac, and again after a crash.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use doorman::{ACTIVITY_SOCKET, Activity};

const FIREWALL: &str = "system/com.local.doorman";
const FIREWALL_FILE: &str = "/Library/LaunchDaemons/com.local.doorman.plist";
const DOOR: &str = "com.local.doorman.menu";
/// After 20 seconds, launchd ends a program that doesn't stop by itself.
const PATIENCE: Duration = Duration::from_secs(25);

/// Closes the door and stops the firewall, which puts the network back. They stay installed, so both are back when the
/// Mac restarts.
pub fn quit() -> io::Result<()> {
    require_root()?;
    let user = fs::metadata("/dev/console")?.uid(); // whoever is logged in
    let door = format!("gui/{user}/{DOOR}");
    if is_loaded(&door) {
        let _ = launchctl(&["bootout", &door]); // if someone has opened it by hand, launchd doesn't have it
    }
    // Last, because it can be the firewall that does this.
    if is_loaded(FIREWALL) {
        let _ = launchctl(&["bootout", FIREWALL]); // it complains if that takes a moment
        wait_until(|| !is_loaded(FIREWALL), "the firewall doesn't stop")?;
    }
    Ok(())
}

/// Starts the firewall again. Returns once it answers.
pub fn start() -> io::Result<()> {
    require_root()?;
    if !is_loaded(FIREWALL) {
        launchctl(&["bootstrap", "system", FIREWALL_FILE])?;
    }
    wait_until(|| Activity::read(ACTIVITY_SOCKET).is_ok(), "the firewall doesn't start")
}

/// The error has macOS ask for an administrator's password.
fn require_root() -> io::Result<()> {
    // SAFETY: this only returns a number.
    if unsafe { libc::geteuid() } == 0 { Ok(()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
}

/// Whether the user is logged in at the screen.
pub fn has_session(user: u32) -> bool {
    is_loaded(&format!("gui/{user}"))
}

fn is_loaded(service: &str) -> bool {
    launchctl(&["print", service]).is_ok()
}

fn launchctl(arguments: &[&str]) -> io::Result<()> {
    let output = Command::new("/bin/launchctl").args(arguments).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

fn wait_until(condition: impl Fn() -> bool, problem: &str) -> io::Result<()> {
    let start = Instant::now();
    while !condition() {
        if start.elapsed() > PATIENCE {
            return Err(io::Error::other(problem));
        }
        sleep(Duration::from_millis(200));
    }
    Ok(())
}
