//! Opens a report of a problem where someone can send it. They do that themselves.

use std::io::{self, ErrorKind, Write};
use std::process::{Command, Stdio};

use doorman::{ACTIVITY_SOCKET, MailAddress, ProblemReport, REPORT_ADDRESS, Way};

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
    run(Command::new("/usr/bin/open").arg(&link.address), "")?;
    let how =
        if link.has_text { "" } else { "It is too long for a link, so it’s on the clipboard. Paste it with ⌘V.\n" };
    Ok(format!("The report is open in {place}.\n{how}"))
}

/// Without the firewall, nothing keeps curl from reading it.
fn mail_address() -> io::Result<MailAddress> {
    MailAddress::read(ACTIVITY_SOCKET).or_else(|error| {
        if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::PermissionDenied) {
            return Err(error);
        }
        let options = ["--disable", "--silent", "--show-error", "--proto", "=https", "--max-time", "5"];
        let text = run(Command::new("/usr/bin/curl").args(options).arg(REPORT_ADDRESS), "")?;
        text.parse().map_err(|_| io::Error::other("the file has something else"))
    })
}

fn copy(text: &str) -> io::Result<()> {
    // Without this, it takes the text for an old encoding.
    run(Command::new("/usr/bin/pbcopy").env("LC_CTYPE", "UTF-8"), text).map(drop)
}

/// Returns what the program prints.
fn run(command: &mut Command, input: &str) -> io::Result<String> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    child.stdin.take().expect("stdin is piped").write_all(input.as_bytes())?;
    let output = child.wait_with_output()?;
    let [text, problem] = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    if output.status.success() { Ok(text) } else { Err(io::Error::other(problem.trim().to_string())) }
}
