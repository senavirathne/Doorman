//! Where the trial writes what happens: to its output, or to a file if it runs as a service, which has no output.
//!
//! A thread of its own does that. Windows can need most of a second for a single line, and no connection may wait for that.

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, OnceLock};
use std::thread;

static FILE: OnceLock<File> = OnceLock::new();

enum Task {
    Write(String),
    /// Tells when all tasks before are done.
    Finish(Sender<()>),
}

static WRITER: LazyLock<Sender<Task>> = LazyLock::new(|| {
    let (writer, tasks) = channel();
    thread::spawn(move || {
        for task in tasks {
            // There is nobody left to tell if one of these fails.
            let _ = match task {
                Task::Write(line) => write_now(&line),
                Task::Finish(finished) => finished.send(()).map_err(io::Error::other),
            };
        }
    });
    writer
});

pub fn to_file(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(file); // once is enough
    Ok(())
}

fn write_now(line: &str) -> io::Result<()> {
    match FILE.get() {
        Some(mut file) => writeln!(file, "{line}"),
        None => writeln!(io::stdout(), "{line}"),
    }
}

/// Writes one line, soon.
pub fn write(line: Arguments) {
    let _ = WRITER.send(Task::Write(line.to_string())); // the thread is always there
}

/// Waits until all lines are written. The program has to do this before it ends.
pub fn finish() {
    let (finished, wait) = channel();
    let _ = WRITER.send(Task::Finish(finished));
    let _ = wait.recv();
}

#[macro_export]
macro_rules! log {
    ($($part:tt)*) => { $crate::log::write(format_args!($($part)*)) };
}
