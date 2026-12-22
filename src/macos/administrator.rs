use std::env;
use std::io;
use std::process::Command;

use doorman::{administrator_answer, administrator_script};

/// Has macOS ask an administrator whether the command may run as root. Returns what it wrote.
pub fn ask_administrator(purpose: &str, arguments: &[&str]) -> io::Result<String> {
    let script = administrator_script(purpose, &env::current_dir()?, arguments);
    let output = Command::new("/usr/bin/osascript").args(["-e", &script]).output()?;
    let result = String::from_utf8_lossy(&output.stdout);
    match administrator_answer(result.strip_suffix('\n').unwrap_or(&result)) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(io::Error::other("cancelled, so nothing has changed")),
        Err(problem) => Err(io::Error::other(problem.trim_start_matches("doorman: ").to_string())),
    }
}
