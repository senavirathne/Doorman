//! Gets small files from the web, such as icons, with the curl that comes with macOS, as a user without any rights.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use super::blocklists::NOBODY;
use super::packet_filter::EXEMPT_GROUP;

const MAX_SECONDS: &str = "4";
const MAX_BYTES: usize = 200_000;
const END_OF_HEADER: &[u8] = b"</head>";

/// No more than an icon or the header of a page needs.
pub fn download(address: &str) -> io::Result<Vec<u8>> {
    let mut curl = Command::new("/usr/bin/curl");
    curl.args(["--disable", "--silent", "--show-error", "--location", "--max-redirs", "3", "--compressed"]);
    curl.args(["--proto", "=https", "--max-time", MAX_SECONDS, "--url", address]);
    curl.env_clear().uid(NOBODY).gid(EXEMPT_GROUP).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut curl = curl.spawn()?;
    let mut output = curl.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (mut bytes, mut buffer) = (Vec::new(), [0; 16 * 1024]);
    loop {
        let length = output.read(&mut buffer)?;
        let searched = bytes.len().saturating_sub(END_OF_HEADER.len());
        bytes.extend(&buffer[..length]);
        let is_enough = bytes[searched..].windows(END_OF_HEADER.len()).any(|part| part == END_OF_HEADER);
        if is_enough || bytes.len() > MAX_BYTES {
            curl.kill()?;
            curl.wait()?;
            return Ok(bytes);
        }
        if length == 0 {
            break;
        }
    }
    let result = curl.wait_with_output()?;
    let problem = String::from_utf8_lossy(&result.stderr).trim().to_string();
    if result.status.success() { Ok(bytes) } else { Err(io::Error::other(problem)) }
}
