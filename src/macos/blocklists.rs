//! Downloads blocklists with the curl that comes with macOS, as a user without any rights.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use doorman::{Download, ListAddress};

use super::packet_filter::EXEMPT_GROUP;

pub(super) const NOBODY: libc::uid_t = -2i32 as libc::uid_t;
const MAX_SECONDS: &str = "120";
const MAX_BYTES: &str = "100000000";

/// Unless the server still has the version that Doorman knows, by the server's ETag.
pub fn download(address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
    let mut curl = Command::new("/usr/bin/curl");
    curl.args(["--disable", "--silent", "--show-error", "--fail", "--location", "--compressed"]);
    curl.args(["--proto", "=https", "--max-time", MAX_SECONDS, "--max-filesize", MAX_BYTES]);
    curl.args(["--write-out", "%{stderr}%{http_code} %header{etag}"]);
    if let Some(version) = known {
        curl.args(["--header", &format!("If-None-Match: {version}")]);
    }
    curl.args(["--url", &address.to_string()]);
    let output = curl.env_clear().uid(NOBODY).gid(EXEMPT_GROUP).output()?;
    let result = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(io::Error::other(result.lines().next().unwrap_or("curl failed").to_string()));
    }
    let (code, version) = result.trim().split_once(' ').unwrap_or((result.trim(), ""));
    if code == "304" {
        return Ok(Download::Unchanged);
    }
    let version = (!version.is_empty()).then(|| version.to_string());
    Ok(Download::New { text: String::from_utf8_lossy(&output.stdout).into_owned(), version })
}
