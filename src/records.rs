//! Folders with a file for each day, which is named like `2026-12-22`.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::Day;

/// The files of the last days, today included, from the oldest on.
pub(crate) fn recent(folder: &Path, today: Day, days: u16) -> Vec<(Day, PathBuf)> {
    let mut files = files(folder).unwrap_or_default();
    files.retain(|(day, _)| (0..i64::from(days)).contains(&age(*day, today)));
    files.sort();
    files
}

/// Removes all files.
pub(crate) fn forget(folder: &Path) -> io::Result<()> {
    forget_if(folder, |_| true)
}

/// Removes the files of the days for which this is true.
pub(crate) fn forget_if(folder: &Path, is_old: impl Fn(Day) -> bool) -> io::Result<()> {
    let files = files(folder).unwrap_or_default();
    files.into_iter().filter(|(day, _)| is_old(*day)).try_for_each(|(_, file)| fs::remove_file(file))
}

/// The bytes of each file, from the oldest on.
pub(crate) fn sizes(folder: &Path) -> Vec<(Day, u64)> {
    let mut files = files(folder).unwrap_or_default();
    files.sort();
    files.iter().filter_map(|(day, file)| Some((*day, fs::metadata(file).ok()?.len()))).collect()
}

/// Leaves only what comes after the first bytes of a file, from the next line on.
pub(crate) fn cut(file: &Path, bytes: u64) -> io::Result<()> {
    let mut old = BufReader::new(File::open(file)?);
    old.seek(SeekFrom::Start(bytes.saturating_sub(1)))?; // so that nothing more goes if a line begins right there
    if bytes > 0 {
        old.skip_until(b'\n')?;
    }
    let new = file.with_extension("new");
    io::copy(&mut old, &mut File::create(&new)?)?;
    fs::rename(new, file)
}

fn age(day: Day, today: Day) -> i64 {
    today.number() - day.number()
}

fn files(folder: &Path) -> io::Result<Vec<(Day, PathBuf)>> {
    let paths = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
    let day = |path: &PathBuf| path.file_name()?.to_str()?.parse().ok();
    Ok(paths.into_iter().filter_map(|path| Some((day(&path)?, path))).collect())
}
