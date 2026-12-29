//! Opens a report of a problem where someone can send it. They do that themselves.

use std::io::{self, ErrorKind};

use doorman::{ACTIVITY_SOCKET, MailAddress, ProblemReport, REPORT_ADDRESS, Way};

#[cfg(not(windows))]
use mac::{PASTE, copy, open_link, page};
#[cfg(windows)]
use windows::{PASTE, copy, open_link, page};

/// Returns what to tell them.
pub fn open(report: &ProblemReport, way: Way) -> io::Result<String> {
    let (link, place) = match way {
        Way::GitHub => (report.issue(), "your browser. Nothing is sent until you create the issue there".to_string()),
        Way::Mail => {
            let address = mail_address().map_err(|_| {
                io::Error::other("The mail address for reports can’t be read right now. Please use GitHub instead.")
            })?;
            (report.mail(&address), format!("your mail app, for {address}. Nothing is sent until you send it there"))
        }
    };
    if !link.has_text {
        copy(&report.to_string())?;
    }
    open_link(&link.address)?;
    let how = format!("It is too long for a link, so it’s on the clipboard. Paste it with {PASTE}.\n");
    Ok(format!("The report is open in {place}.\n{}", if link.has_text { "" } else { &how }))
}

/// Without the firewall, nothing keeps this program from reading it.
fn mail_address() -> io::Result<MailAddress> {
    MailAddress::read(ACTIVITY_SOCKET).or_else(|error| {
        if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::PermissionDenied) {
            return Err(error);
        }
        page(REPORT_ADDRESS)?.parse().map_err(|_| io::Error::other("the file has something else"))
    })
}

#[cfg(not(windows))]
mod mac {
    use std::io::{self, Write};
    use std::process::{Command, Stdio};

    pub const PASTE: &str = "⌘V";

    pub fn open_link(address: &str) -> io::Result<()> {
        run(Command::new("/usr/bin/open").arg(address), "").map(drop)
    }

    pub fn copy(text: &str) -> io::Result<()> {
        // Without this, it takes the text for an old encoding.
        run(Command::new("/usr/bin/pbcopy").env("LC_CTYPE", "UTF-8"), text).map(drop)
    }

    pub fn page(address: &str) -> io::Result<String> {
        let options = ["--disable", "--silent", "--show-error", "--proto", "=https", "--max-time", "5"];
        run(Command::new("/usr/bin/curl").args(options).arg(address), "")
    }

    /// Returns what the program prints.
    fn run(command: &mut Command, input: &str) -> io::Result<String> {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        child.stdin.take().expect("stdin is piped").write_all(input.as_bytes())?;
        let output = child.wait_with_output()?;
        let [text, problem] = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        if output.status.success() { Ok(text) } else { Err(io::Error::other(problem.trim().to_string())) }
    }
}

#[cfg(windows)]
mod windows {
    use std::io::{self, Write};
    use std::process::{Command, Stdio};
    use std::ptr;

    use doorman_network::windows::wide;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub const PASTE: &str = "Ctrl+V";

    pub fn open_link(address: &str) -> io::Result<()> {
        const LAST_ERROR: usize = 32; // all that is higher means that it has worked
        let address = wide(address);
        let (none, nowhere) = (ptr::null(), ptr::null_mut());
        // SAFETY: the address ends with a 0, and lives longer than the call.
        let result = unsafe { ShellExecuteW(nowhere, none, address.as_ptr(), none, none, SW_SHOWNORMAL) };
        if result as usize > LAST_ERROR { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn copy(text: &str) -> io::Result<()> {
        const MARK: u16 = 0xfeff; // without it, Windows takes the text for an old encoding
        let bytes: Vec<u8> = [MARK].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let mut clip = Command::new(r"C:\Windows\System32\clip.exe").stdin(Stdio::piped()).spawn()?;
        clip.stdin.take().expect("stdin is piped").write_all(&bytes)?;
        if clip.wait()?.success() { Ok(()) } else { Err(io::Error::other("the clipboard isn’t there")) }
    }

    pub fn page(address: &str) -> io::Result<String> {
        crate::windows::page(address).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}
