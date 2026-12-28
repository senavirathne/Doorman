//! Where the trial writes what happens: to its output, or to a file if it runs as a service, which has no output.

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub fn to_file(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(Mutex::new(file)); // once is enough
    Ok(())
}

/// Writes one line.
pub fn write(line: Arguments) {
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
