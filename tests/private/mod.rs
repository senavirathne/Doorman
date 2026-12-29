//! Who can read a file.

use std::path::Path;

/// Windows itself and administrators can read any file, like root on a Mac.
pub const ONLY_THE_OWNER: &str =
    if cfg!(windows) { r"OWNER RIGHTS:(F) NT AUTHORITY\SYSTEM:(F) BUILTIN\Administrators:(F)" } else { "600" };

#[cfg(unix)]
pub fn readers(file: &Path) -> String {
    format!("{:o}", std::os::unix::fs::MetadataExt::mode(&file.metadata().unwrap()) & 0o777)
}

#[cfg(windows)]
pub fn readers(file: &Path) -> String {
    let output = std::process::Command::new("icacls").arg(file).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).replace(&file.display().to_string(), "");
    text.lines().map(str::trim).filter(|line| line.ends_with(')')).collect::<Vec<_>>().join(" ")
}
