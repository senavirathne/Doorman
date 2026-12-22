//! Folders with a file for each day, which is named like `2026-12-22`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Day;

/// The files of the last days, today included, from the oldest on.
pub(crate) fn recent(folder: &Path, today: Day, days: u16) -> Vec<(Day, PathBuf)> {
    let mut files = files(folder).unwrap_or_default();
    files.retain(|(day, _)| (0..i64::from(days)).contains(&age(*day, today)));
    files.sort();
    files
}

/// Prepares the folder for a new file, and removes those that are too old.
pub(crate) fn tidy(folder: &Path, today: Day, days: u16) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let old = files(folder)?.into_iter().filter(|(day, _)| age(*day, today) >= i64::from(days));
    old.into_iter().try_for_each(|(_, file)| fs::remove_file(file))
}

fn age(day: Day, today: Day) -> i64 {
    today.number() - day.number()
}

fn files(folder: &Path) -> io::Result<Vec<(Day, PathBuf)>> {
    let paths = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
    let day = |path: &PathBuf| path.file_name()?.to_str()?.parse().ok();
    Ok(paths.into_iter().filter_map(|path| Some((day(&path)?, path))).collect())
}
