//! What went wrong in the firewall. A file has the latest of it, also after the firewall has ended.

use std::fs;
use std::io::{self, ErrorKind};
use std::panic;
use std::path::PathBuf;

use crate::Moment;

/// So many are in the file.
const MOST: usize = 20;

/// What an error says, and its details. A mistake in the rules shows the line, which can name an app and a site.
pub fn without_details(error: &io::Error) -> (String, String) {
    let error = error.to_string();
    let (problem, line) = error.split_once(", found ").unwrap_or((&error, ""));
    (problem.to_string(), line.to_string())
}

/// Runs the firewall. If it can't go on, or if one of its many tasks ends because of a mistake in the code, that gets noted.
/// Nobody would hear of it otherwise. The function takes the problem and its details.
pub fn note_problems(note: fn(&str, &str), run: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    panic::set_hook(Box::new(move |panic| {
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        note(&format!("a mistake in the code, at {place}"), &panic.to_string());
    }));
    run().inspect_err(|error| {
        let (problem, details) = without_details(error);
        note(&format!("can't go on: {problem}"), &details);
    })
}

pub struct Problems {
    file: PathBuf,
}

impl Problems {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    /// From the oldest on, such as `2026-12-25 20:31 can't save the data use: No space left on device`.
    pub fn list(&self) -> io::Result<Vec<String>> {
        match fs::read_to_string(&self.file) {
            Ok(text) => Ok(text.lines().map(str::to_string).collect()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// Each problem is there once, with the latest minute. So one that comes back all the time hides no other, and the disk
    /// has little to do.
    pub fn add(&self, now: Moment, problem: &str) -> io::Result<()> {
        let problem = problem.split_whitespace().collect::<Vec<_>>().join(" ");
        let minute = format!("{} {:02}:{:02}", now.day, now.hour, now.minute);
        let mut lines = self.list()?;
        if lines.iter().any(|line| line.starts_with(&minute) && is_about(line, &problem)) {
            return Ok(());
        }
        lines.retain(|line| !is_about(line, &problem));
        lines.push(format!("{minute} {problem}"));
        let latest = &lines[lines.len().saturating_sub(MOST)..];
        fs::write(&self.file, latest.iter().map(|line| format!("{line}\n")).collect::<String>())
    }
}

/// Whether a line has the same problem. Its numbers can differ, such as those of a port or of milliseconds.
fn is_about(line: &str, problem: &str) -> bool {
    let words = |text: &str| text.chars().filter(|letter| !letter.is_ascii_digit()).collect::<String>();
    line.splitn(3, ' ').nth(2).is_some_and(|other| words(other) == words(problem))
}
