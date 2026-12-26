//! What someone has exported from the log, so that the next export can leave it out.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::files::delete;
use crate::report::surroundings;
use crate::{Host, Summary};

/// Where Doorman keeps files for the current user.
pub fn user_folder() -> PathBuf {
    env::home_dir().unwrap_or_default().join("Library/Application Support/Doorman")
}

/// The latest ones, which take less than 1 MB.
const LINES_KEPT: usize = 50_000;

/// The lines of all exports. The file holds only their hashes, because every program of the user can read it.
pub struct Exported {
    file: PathBuf,
}

impl Exported {
    pub fn new(folder: impl AsRef<Path>) -> Self {
        Self { file: folder.as_ref().join("exported") }
    }

    /// Remembers these lines.
    pub fn add(&self, summaries: &[Summary]) -> io::Result<()> {
        let known = self.lines();
        let new: HashSet<String> = summaries.iter().map(|summary| line(summary, &summary.place)).collect();
        let new: String = new.difference(&known).map(|line| format!("{line}\n")).collect();
        self.file.parent().map_or(Ok(()), fs::create_dir_all)?;
        let text = fs::read_to_string(&self.file).unwrap_or_default() + &new;
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        fs::write(&self.file, lines[lines.len().saturating_sub(LINES_KEPT)..].concat())
    }

    /// Leaves out the lines that were in an export, alone or as a part of their domain.
    pub(crate) fn leave_out(&self, summaries: &mut Vec<Summary>) {
        let known = self.lines();
        let is_known = |summary: &Summary, place: &Host| known.contains(&line(summary, place));
        summaries
            .retain(|summary| !is_known(summary, &summary.place) && !is_known(summary, &surroundings(&summary.place)));
    }

    pub(crate) fn forget(&self) -> io::Result<()> {
        delete(&self.file)
    }

    fn lines(&self) -> HashSet<String> {
        fs::read_to_string(&self.file).unwrap_or_default().lines().map(str::to_string).collect()
    }
}

fn line(summary: &Summary, place: &Host) -> String {
    let (app, started_by) = summary.origin();
    hash(&format!("{app}\t{started_by}\t{place}"))
}

/// Stands for a text in a file that others can read.
pub(crate) fn hash(text: &str) -> String {
    Sha256::digest(text).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}
