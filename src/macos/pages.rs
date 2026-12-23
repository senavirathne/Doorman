//! Gets small files from the web, such as icons.

use std::io::{self, Read};
use std::process::Stdio;

use super::curl::curl;

const MAX_SECONDS: &str = "4";
const MAX_BYTES: usize = 200_000;
const END_OF_HEADER: &[u8] = b"</head>";

/// No more than an icon or the header of a page needs.
pub fn download(address: &str) -> io::Result<Vec<u8>> {
    let mut curl = curl();
    curl.args(["--max-redirs", "3", "--max-time", MAX_SECONDS, "--url", address]);
    let mut curl = curl.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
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
