//! Downloads blocklists.

use std::io;

use doorman::{Download, ListAddress};

use super::curl::curl;

const MAX_SECONDS: &str = "120";
const MAX_BYTES: &str = "100000000";

/// Unless the server still has the version that Doorman knows, by the server's ETag.
pub fn download(address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
    let mut curl = curl();
    curl.args(["--fail", "--max-time", MAX_SECONDS, "--max-filesize", MAX_BYTES]);
    curl.args(["--write-out", "%{stderr}%{http_code} %header{etag}"]);
    if let Some(version) = known {
        curl.args(["--header", &format!("If-None-Match: {version}")]);
    }
    curl.args(["--url", &address.to_string()]);
    let output = curl.output()?;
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
