//! What several parts of Doorman do with files.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::{fs, process};

/// More than any list or saved state has. People can pick a film by mistake.
const MOST_BYTES: u64 = 32 * 1024 * 1024;

/// Reads a file that someone has chosen. If it isn't a text, whoever wants to use it says what it should be.
pub fn read_text(file: &Path) -> io::Result<String> {
    let named = |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", file.display()));
    if fs::metadata(file).map_err(named)?.len() > MOST_BYTES {
        return Err(named(io::Error::other("this file is too large")));
    }
    fs::read(file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(named)
}

/// Nothing if there is no such file.
pub(crate) fn read_if_there(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        text => text,
    }
}

/// Changes the file in one step: a reader sees the old text or the new one.
pub(crate) fn replace(file: &Path, text: &str) -> io::Result<()> {
    let new = file.with_extension(format!("new-{}", process::id()));
    fs::write(&new, text)?;
    fs::rename(new, file)
}

/// A file or a folder, unless it is gone already.
pub(crate) fn delete(path: &Path) -> io::Result<()> {
    let result = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match result {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
