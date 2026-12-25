//! Removes Doorman from this Mac.

use std::io::{self, ErrorKind};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

use super::{approval, launchd, packet_filter};
use doorman::PROBLEMS;

const APP: &str = "/Applications/Doorman.app";
const PROGRAM: &str = "/Library/PrivilegedHelperTools/doorman";

/// What the installer has put there, and what Doorman writes for itself.
const PARTS: [&str; 12] = [
    APP,
    "/Library/PrivilegedHelperTools/Doorman Approval.app",
    "/Library/LaunchDaemons/com.local.doorman.plist",
    "/Library/LaunchAgents/com.local.doorman.menu.plist",
    "/usr/local/bin/doorman",
    "/var/db/doorman",
    PROBLEMS,
    "/var/run/doorman.lock",
    "/var/run/doorman.sock",
    "/etc/doorman.off", // if someone installs it again, it is on
    "/etc/doorman.installed",
    PROGRAM, // last, so that the command is there for another try if something goes wrong
];

/// What each user has of it, below their home folder. macOS keeps the others for the app.
const PARTS_OF_USERS: [&str; 5] = [
    "Library/Application Support/Doorman",
    "Library/Caches/com.local.doorman.menu",
    "Library/HTTPStorages/com.local.doorman.menu",
    "Library/Preferences/com.local.doorman.menu.plist",
    "Library/WebKit/com.local.doorman.menu",
];

/// Stops Doorman and deletes it. The rules, profiles and lists stay for the next time, unless everything should go.
pub fn uninstall(everything: bool) -> io::Result<()> {
    launchd::quit()?;
    let mut parts = if everything { rules()? } else { Vec::new() };
    for home in files_in("/Users")? {
        parts.extend(PARTS_OF_USERS.map(|part| home.join(part)));
    }
    parts.extend(PARTS.map(PathBuf::from));
    // All of it, also after something that can't be removed. The firewall forgets its rules itself, unless it was killed.
    let mut results = vec![packet_filter::forget_rules(), forget_right()];
    results.extend(parts.iter().map(|part| delete(part)));
    results.into_iter().collect()
}

/// With the profiles and lists, whose names begin in the same way.
fn rules() -> io::Result<Vec<PathBuf>> {
    let mut files = files_in("/etc")?;
    files.retain(|file| file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("doorman.")));
    Ok(files)
}

/// For the firewall. Another process does it, because launchd ends this one and its group on the way.
pub fn uninstall_later(everything: bool) -> io::Result<()> {
    let mut command = Command::new(PROGRAM);
    command.arg("uninstall").args(everything.then_some("everything"));
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.process_group(0).spawn().map(drop)
}

/// Whether someone at the screen has moved the app away. Only the firewall that the installer has put there has one.
pub fn is_app_gone() -> bool {
    let is_installed = env::current_exe().is_ok_and(|program| program == Path::new(PROGRAM));
    is_installed && !Path::new(APP).exists() && approval::at_the_screen().is_some()
}

fn files_in(folder: &str) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect()
}

/// Whatever it is: a file, a link or a folder. It can be gone already.
fn delete(path: &Path) -> io::Result<()> {
    let result = fs::symlink_metadata(path)
        .and_then(|about| if about.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) });
    match result {
        Err(error) if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Err(io::Error::new(error.kind(), format!("can't delete {}: {error}", path.display())))
        }
        _ => Ok(()),
    }
}

/// The right is only there if someone has switched Doorman's questions off. Otherwise, macOS says that it isn't there.
fn forget_right() -> io::Result<()> {
    let right = approval::RIGHT.to_string_lossy();
    Command::new("/usr/bin/security").args(["authorizationdb", "remove", &right]).output().map(drop)
}
