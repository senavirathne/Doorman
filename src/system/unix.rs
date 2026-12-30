//! For macOS, and for Linux, where the tests run too.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::mem;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;

use tokio::net::UnixListener;

use crate::{Day, Moment};

pub(crate) use std::os::unix::fs::symlink as link;
pub use std::os::unix::net::UnixStream as LocalStream;
pub use tokio::net::UnixStream as LocalClient;

/// Where the menu bar app and the command line tool find the firewall.
pub const ACTIVITY_SOCKET: &str = "/var/run/doorman.sock";

/// The rules in force. Only administrators may change them, so an app can't allow itself. All that someone sets up is next to
/// them.
pub fn rules_path() -> PathBuf {
    "/etc/doorman.rules".into()
}

/// The data use, the log of connections and the like go into this folder.
pub fn records_path() -> PathBuf {
    "/var/db/doorman".into()
}

/// Where the firewall writes what went wrong.
pub fn problems_path() -> PathBuf {
    "/var/log/doorman.log".into()
}

/// Where Doorman keeps files for the current user.
pub fn user_folder() -> PathBuf {
    env::home_dir().unwrap_or_default().join("Library/Application Support/Doorman")
}

/// The table of countries, which comes with the app.
pub fn countries_path() -> PathBuf {
    "/Applications/Doorman.app/Contents/Resources/countries".into()
}

pub struct LocalListener(UnixListener);

impl LocalListener {
    /// Takes the place of one that has ended.
    pub fn bind(socket: impl AsRef<Path>) -> io::Result<Self> {
        let _ = fs::remove_file(&socket);
        UnixListener::bind(socket).map(Self)
    }

    pub async fn accept(&mut self) -> io::Result<LocalClient> {
        self.0.accept().await.map(|(client, _)| client)
    }
}

/// The rights of the socket's file say who may ask.
pub(crate) fn check_client(_: &LocalClient) -> io::Result<()> {
    Ok(())
}

/// The number of the user whose program asks.
pub(crate) fn user_of(client: &LocalClient) -> io::Result<u32> {
    Ok(client.peer_cred()?.uid())
}

/// A Mac shows the question for an approval in front by itself.
pub(crate) fn make_way_for_dialog() {}

/// Only Windows has a strict mode.
pub(crate) fn is_shut_out() -> bool {
    false
}

pub(crate) fn local_time() -> Moment {
    // SAFETY: the time and the result outlive both calls, and all zeros are a valid `tm`.
    let now = unsafe {
        let mut now: libc::tm = mem::zeroed();
        libc::localtime_r(&libc::time(ptr::null_mut()), &mut now);
        now
    };
    let day = Day { year: (now.tm_year + 1900) as u16, month: (now.tm_mon + 1) as u8, day: now.tm_mday as u8 };
    Moment { day, hour: now.tm_hour as u8, minute: now.tm_min as u8, second: now.tm_sec as u8 }
}

/// Bytes that nobody can guess.
pub(crate) fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    // SAFETY: the buffer has the stated length.
    let result = unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), LENGTH) };
    assert_eq!(result, 0, "the kernel has random numbers for so few bytes");
    bytes
}

/// A new file that only its owner and administrators can read. It fails if there is one.
pub fn create_private(file: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)
}

/// Only Windows has other stand-ins for programs than links.
pub(crate) fn program_behind(_: &Path) -> Option<PathBuf> {
    None
}

/// Such as `macOS 26.1, Apple silicon`.
pub(crate) fn this_system() -> String {
    let answer = Command::new("/usr/bin/sw_vers").arg("-productVersion").output();
    let version = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).trim().to_string()).unwrap_or_default();
    let chip = if cfg!(target_arch = "aarch64") { "Apple silicon" } else { "Intel" };
    format!("macOS {version}, {chip}")
}

/// Whether this program works for somebody else than the person at the screen, whose files it shouldn't touch.
pub fn is_other_user() -> bool {
    is_root()
}

/// Whether this program may do everything itself.
pub fn is_root() -> bool {
    // SAFETY: this only returns a number.
    unsafe { libc::geteuid() == 0 }
}

/// Reads a line from the keyboard, without showing it. Fails if nobody is at one.
pub fn read_hidden(prompt: &str) -> io::Result<String> {
    let terminal = File::options().read(true).write(true).open("/dev/tty")?;
    let mut line = String::new();
    // SAFETY: the settings outlive the calls, and all zeros are valid in them.
    let settings = unsafe {
        let mut settings: libc::termios = mem::zeroed();
        check(libc::tcgetattr(terminal.as_raw_fd(), &raw mut settings))?;
        settings
    };
    let hidden = libc::termios { c_lflag: settings.c_lflag & !libc::ECHO, ..settings };
    (&terminal).write_all(prompt.as_bytes())?;
    // SAFETY: as above.
    check(unsafe { libc::tcsetattr(terminal.as_raw_fd(), libc::TCSAFLUSH, &raw const hidden) })?;
    let result = BufReader::new(&terminal).read_line(&mut line);
    // SAFETY: as above.
    check(unsafe { libc::tcsetattr(terminal.as_raw_fd(), libc::TCSAFLUSH, &raw const settings) })?;
    (&terminal).write_all(b"\n")?;
    result.map(|_| line.trim_end_matches('\n').to_string())
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
