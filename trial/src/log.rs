//! Where the trial writes what happens: to its output, or to a file if it runs as a service, which has no output.

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::thread;
use std::time::Instant;

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub fn to_file(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(Mutex::new(file)); // once is enough
    Ok(())
}

/// An experiment: how long the writing takes, and what changes if a thread of its own does it.
pub static SLOWEST: AtomicU64 = AtomicU64::new(0);
pub static SLOW: AtomicU64 = AtomicU64::new(0);
static LINES: LazyLock<Option<Mutex<Sender<String>>>> = LazyLock::new(|| {
    (std::env::var("TRIAL_LOG").as_deref() == Ok("thread")).then(|| {
        let (sender, lines) = channel::<String>();
        thread::spawn(move || lines.iter().for_each(|line| write_now(format_args!("{line}"))));
        Mutex::new(sender)
    })
});

pub fn write(line: Arguments) {
    match &*LINES {
        Some(sender) => drop(sender.lock().unwrap().send(line.to_string())),
        None => write_now(line),
    }
}

/// Writes one line.
fn write_now(line: Arguments) {
    let start = Instant::now();
    write_line(line);
    let time = start.elapsed().as_micros() as u64;
    SLOWEST.fetch_max(time, Ordering::Relaxed);
    if time > 2_000 {
        SLOW.fetch_add(1, Ordering::Relaxed);
    }
}

fn write_line(line: Arguments) {
    // There is nobody left to tell if this fails.
    let _ = match FILE.get() {
        Some(file) => writeln!(file.lock().unwrap(), "{line}"),
        None => writeln!(io::stdout(), "{line}"),
    };
}

#[macro_export]
macro_rules! log {
    ($($part:tt)*) => { $crate::log::write(format_args!($($part)*)) };
}
