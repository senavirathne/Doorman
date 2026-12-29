//! Where to write what happens: to the output, or to a file if this runs as a service, which has no output.
//!
//! A thread of its own does that. Windows can need most of a second for a single line, and no connection may wait for that.
//! All lines that wait are written at once.

use std::fmt::{Arguments, Display};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::iter;
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, OnceLock};
use std::thread;

static FILE: OnceLock<File> = OnceLock::new();
static ON_PROBLEM: OnceLock<Box<OnProblem>> = OnceLock::new();

type OnProblem = dyn Fn(&str, &str) + Send + Sync;

enum Task {
    Write(String),
    /// Tells when all tasks before are done.
    Finish(Sender<()>),
}

static WRITER: LazyLock<Sender<Task>> = LazyLock::new(|| {
    let (writer, tasks) = channel();
    thread::spawn(move || {
        while let Ok(first) = tasks.recv() {
            let (mut lines, mut waiting) = (String::new(), Vec::new());
            for task in iter::once(first).chain(tasks.try_iter()) {
                match task {
                    Task::Write(line) => lines.push_str(&line),
                    Task::Finish(finished) => waiting.push(finished),
                }
            }
            let _ = write_now(&lines); // there is nobody left to tell if this fails
            for finished in waiting {
                let _ = finished.send(());
            }
        }
    });
    writer
});

pub fn to_file(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(file); // once is enough
    Ok(())
}

fn write_now(lines: &str) -> io::Result<()> {
    match FILE.get() {
        Some(mut file) => file.write_all(lines.as_bytes()),
        None => io::stdout().write_all(lines.as_bytes()),
    }
}

/// Writes one line, soon.
pub fn write(line: Arguments) {
    let _ = WRITER.send(Task::Write(format!("{line}\n"))); // the thread is always there
}

/// For what shouldn't happen. Only the details may say something about what someone does.
pub fn problem(what: &str, details: impl Display) {
    match ON_PROBLEM.get() {
        Some(tell) => tell(what, &details.to_string()),
        None => write(format_args!("problem\t{what}: {details}")),
    }
}

/// Hands all problems to somebody else from now on.
pub fn on_problem(tell: impl Fn(&str, &str) + Send + Sync + 'static) {
    let _ = ON_PROBLEM.set(Box::new(tell)); // once is enough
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
