//! Whether people know that Doorman deletes old connections. They get to know it once for each limit that they choose.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::reset::delete;
use crate::{Day, KeepLog, LogLimit, LogNotice};

/// Some people have no icon in the menu bar, and nobody else shows notifications. So many days later, connections go without
/// one.
const LONGEST_WAIT: i64 = 7;

pub(crate) struct LogNotices {
    file: PathBuf,
}

/// What the file says, such as `30 days|2026-12-24|told`.
struct Note {
    choice: KeepLog,
    /// When people have got to know it, or since when nobody was there.
    day: Day,
    is_told: bool,
}

impl LogNotices {
    pub(crate) fn new(folder: &Path) -> Self {
        Self { file: folder.join("log-notice") }
    }

    /// Whether connections may go now because of their age. That is a day after people have got to know it.
    pub(crate) fn allow(&self, limit: &LogLimit, today: Day) -> bool {
        self.note(limit).is_some_and(|Note { day, is_told, .. }| {
            let days = today.number() - day.number();
            days >= if is_told { 1 } else { LONGEST_WAIT }
        })
    }

    /// Tells it, unless people know it. `tell` says whether somebody was there. Returns whether nobody was.
    pub(crate) fn tell(
        &self,
        notice: LogNotice,
        limit: &LogLimit,
        today: Day,
        tell: impl FnOnce(LogNotice) -> bool,
    ) -> io::Result<bool> {
        let note = self.note(limit);
        if note.as_ref().is_some_and(|note| note.is_told) {
            return Ok(false);
        }
        let is_told = tell(notice);
        let day = note.filter(|_| !is_told).map_or(today, |note| note.day);
        self.write(&Note { choice: limit.choice, day, is_told })?;
        Ok(!is_told)
    }

    /// Someone has chosen another limit. If that deletes something at once, they have approved it.
    pub(crate) fn begin(&self, limit: &LogLimit, today: Day, deletes_at_once: bool) -> io::Result<()> {
        if deletes_at_once {
            self.write(&Note { choice: limit.choice, day: today.previous(), is_told: true })
        } else {
            delete(&self.file)
        }
    }

    /// None if it is about another limit.
    fn note(&self, limit: &LogLimit) -> Option<Note> {
        let text = fs::read_to_string(&self.file).ok()?;
        let [choice, day, state] = text.trim_end().split('|').collect::<Vec<_>>()[..] else { return None };
        let note = Note { choice: choice.parse().ok()?, day: day.parse().ok()?, is_told: state == "told" };
        Some(note).filter(|note| note.choice == limit.choice)
    }

    fn write(&self, Note { choice, day, is_told }: &Note) -> io::Result<()> {
        self.file.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(&self.file, format!("{choice}|{day}|{}\n", if *is_told { "told" } else { "waits" }))
    }
}
