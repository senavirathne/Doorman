//! What a list has to do with the connections in the log.

use std::collections::{BTreeSet, HashMap};

use super::{Line, OwnList};
use crate::words::OS;
use crate::{AppPath, Connection, LoggedConnection};

/// How many connections each line of a list covers.
pub struct Coverage<'a> {
    /// All in the log.
    pub connections: usize,
    /// Those that the list covers.
    pub covered: usize,
    pub lines: Vec<LineCoverage<'a>>,
}

pub struct LineCoverage<'a> {
    pub line: &'a Line,
    pub connections: usize,
    /// Whose connections they are.
    pub programs: BTreeSet<AppPath>,
}

impl OwnList {
    /// Counts for the first lines only, because it takes too long for thousands.
    pub fn coverage(&self, log: impl IntoIterator<Item = LoggedConnection>) -> Coverage<'_> {
        const LINES: usize = 500;
        let mut counts = HashMap::<(Connection, Option<String>), usize>::new();
        log.into_iter().for_each(|logged| *counts.entry((logged.connection(), logged.path)).or_default() += 1);
        let entries = self.entries();
        let covered =
            counts.iter().filter(|((connection, path), _)| entries.find(connection, path.as_deref()).is_some());
        let covered = covered.map(|(_, count)| count).sum();
        let lines = self.lines().take(LINES).map(|line| LineCoverage::new(line, &counts)).collect();
        Coverage { connections: counts.values().sum(), covered, lines }
    }
}

impl<'a> LineCoverage<'a> {
    fn new(line: &'a Line, counts: &HashMap<(Connection, Option<String>), usize>) -> Self {
        let mut coverage = Self { line, connections: 0, programs: BTreeSet::new() };
        for ((connection, path), count) in counts {
            if line.entries.iter().any(|entry| entry.covers(connection, path.as_deref())) {
                coverage.connections += count;
                coverage.programs.insert(connection.app.bundle());
            }
        }
        coverage
    }

    /// The names of the programs, first those that aren't a part of macOS, such as "Safari" and "parts of macOS: apsd".
    pub fn names(&self) -> Vec<String> {
        let names = |are_macos: bool| {
            let programs = self.programs.iter().filter(|program| program.is_part_of_system() == are_macos);
            programs.map(AppPath::name).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ")
        };
        let (others, macos) = (names(false), names(true));
        let macos = if macos.is_empty() { macos } else { format!("parts of {OS}: {macos}") };
        [others, macos].into_iter().filter(|names| !names.is_empty()).collect()
    }
}
