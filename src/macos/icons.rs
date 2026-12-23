//! Asks sites for their icons, with the curl that comes with macOS, as a user without any rights.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use doorman::{Hostname, image_type};

use super::blocklists::NOBODY;
use super::packet_filter::EXEMPT_GROUP;

const MAX_SECONDS: &str = "4";
const MAX_BYTES: &str = "200000";

/// None if the site has none.
pub fn download(home: &Hostname) -> io::Result<Option<Vec<u8>>> {
    let answer = ask(home.as_str())?;
    if answer.is_some() || home.as_str().starts_with("www.") {
        return Ok(answer);
    }
    ask(&format!("www.{home}")).or(Ok(None)) // that name may not exist
}

fn ask(host: &str) -> io::Result<Option<Vec<u8>>> {
    let mut curl = Command::new("/usr/bin/curl");
    curl.args(["--disable", "--silent", "--show-error", "--location", "--max-redirs", "3", "--proto", "=https"]);
    curl.args(["--max-time", MAX_SECONDS, "--max-filesize", MAX_BYTES]);
    curl.args(["--url", &format!("https://{host}/favicon.ico")]);
    let output = curl.env_clear().uid(NOBODY).gid(EXEMPT_GROUP).output()?;
    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_string()));
    }
    Ok(image_type(&output.stdout).map(|_| output.stdout))
}
