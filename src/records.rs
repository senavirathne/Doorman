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

/// Removes all files.
pub(crate) fn forget(folder: &Path) -> io::Result<()> {
    files(folder).unwrap_or_default().into_iter().try_for_each(|(_, file)| fs::remove_file(file))
}

/// Removes the files that are too old, and then the oldest until the others are small enough. Of the last one, the end
/// stays.
pub(crate) fn limit(folder: &Path, today: Day, days: u16, bytes: u64) -> io::Result<()> {
    tidy(folder, today, days)?;
    let mut files = files(folder)?;
    files.sort();
    let Some((_, last)) = files.pop() else { return Ok(()) };
    for (_, oldest) in files {
        if size(folder) > bytes {
            fs::remove_file(oldest)?;
        }
    }
    if size(folder) > bytes { shorten(&last, bytes / 2) } else { Ok(()) }
}

/// Leaves the last lines, up to so many bytes.
fn shorten(file: &Path, bytes: u64) -> io::Result<()> {
    let text = fs::read(file)?;
    let end = &text[text.len().saturating_sub(bytes as usize)..];
    let start = end.iter().position(|&byte| byte == b'\n').map_or(end.len(), |at| at + 1);
    let new = file.with_extension("new");
    fs::write(&new, &end[start..])?;
    fs::rename(new, file)
}

/// The bytes of all files in the folder.
pub(crate) fn size(folder: &Path) -> u64 {
    let files = files(folder).unwrap_or_default();
    files.iter().filter_map(|(_, file)| fs::metadata(file).ok()).map(|file| file.len()).sum()
}

fn age(day: Day, today: Day) -> i64 {
    today.number() - day.number()
}

fn files(folder: &Path) -> io::Result<Vec<(Day, PathBuf)>> {
    let paths = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
    let day = |path: &PathBuf| path.file_name()?.to_str()?.parse().ok();
    Ok(paths.into_iter().filter_map(|path| Some((day(&path)?, path))).collect())
}
