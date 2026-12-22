//! The lists that the firewall uses. It keeps the public ones up to date.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::time::Instant;

use super::{Blocklist, BlocklistStatus, Download, ListAddress, ListSource, OwnLists, Subject};
use crate::{Connection, ListName, Moment};

/// After a download that failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(600);

/// The folder keeps a copy of each public list: a line with its time and version, and then its text.
pub(crate) struct Blocklists {
    folder: PathBuf,
    own: OwnLists,
    lists: BTreeMap<ListSource, List>,
}

/// What a list has against a connection.
pub(crate) struct Listed {
    pub subject: Subject,
    pub list: String,
}

#[derive(Default)]
struct List {
    entries: Blocklist,
    updated: Option<Moment>,
    version: Option<String>,
    problem: Option<String>,
    last_failure: Option<Instant>,
    /// Of the file, if it is an imported list. That can change at any time.
    modified: Option<SystemTime>,
}

impl Blocklists {
    pub(crate) fn new(folder: PathBuf, own: OwnLists) -> Self {
        Self { folder, own, lists: BTreeMap::new() }
    }

    /// The request is the web address without its host, if that is known.
    pub(crate) fn find(&self, connection: &Connection, request: Option<&str>) -> Option<Listed> {
        let found =
            self.lists.iter().filter_map(|(source, list)| Some((list.entries.find(connection, request)?, source)));
        found.max_by_key(|(subject, _)| *subject).map(|(subject, source)| Listed { subject, list: source.to_string() })
    }

    pub(crate) fn status(&self) -> Vec<BlocklistStatus> {
        let status = self.lists.iter().map(|(source, list)| BlocklistStatus {
            source: source.clone(),
            entries: list.entries.len(),
            updated: list.updated,
            problem: list.problem.clone(),
        });
        status.collect()
    }

    /// Uses these lists and no others, with the latest changes of the imported ones. A public one starts with its
    /// copy, if there is one. Says whether anything has changed.
    pub(crate) fn choose(&mut self, sources: &[ListSource]) -> bool {
        let before = self.lists.len();
        self.lists.retain(|source, _| sources.contains(source));
        let mut has_changed = self.lists.len() < before;
        for source in sources {
            let list = match (source, self.lists.get(source)) {
                (ListSource::Address(_), Some(_)) => continue,
                (ListSource::Address(address), None) => self.copy(address).unwrap_or_default(),
                (ListSource::Own(name), Some(list))
                    if list.modified.is_some() && list.modified == self.modified(name) =>
                {
                    continue;
                }
                (ListSource::Own(name), _) => self.own_list(name),
            };
            let is_same =
                self.lists.get(source).is_some_and(|old| old.problem.is_some() && old.problem == list.problem);
            has_changed |= !is_same;
            self.lists.insert(source.clone(), list);
        }
        has_changed
    }

    /// The lists whose servers have to be asked now, with the versions of the copies.
    pub(crate) fn due(&self, now: Moment) -> Vec<(ListAddress, Option<String>)> {
        let is_due = |list: &List| {
            let is_old = list.updated.is_none_or(|updated| Moment { day: updated.day.next(), ..updated } <= now);
            is_old && list.last_failure.is_none_or(|last| last.elapsed() >= RETRY_INTERVAL)
        };
        let due = self.lists.iter().filter_map(|(source, list)| match source {
            ListSource::Address(address) if is_due(list) => Some((address.clone(), list.version.clone())),
            _ => None,
        });
        due.collect()
    }

    /// Takes note of what the server answered.
    pub(crate) fn update(
        &mut self,
        address: &ListAddress,
        answer: io::Result<Download>,
        now: Moment,
    ) -> io::Result<()> {
        let file = self.file(address);
        let Some(list) = self.lists.get_mut(&ListSource::Address(address.clone())) else { return Ok(()) };
        let (text, version) = match answer {
            Ok(Download::New { text, version }) => (text, version),
            Ok(Download::Unchanged) => (read_copy(&file)?.1, list.version.clone()),
            Err(problem) => {
                list.problem = Some(problem.to_string());
                list.last_failure = Some(Instant::now());
                return Ok(());
            }
        };
        let copy = format!("{now} {}\n{text}", version.as_deref().unwrap_or_default());
        *list = List { entries: text.as_str().into(), updated: Some(now), version, ..List::default() };
        fs::create_dir_all(&self.folder)?;
        fs::write(file, copy)
    }

    fn own_list(&self, name: &ListName) -> List {
        let modified = self.modified(name); // before reading, so that no change goes unnoticed
        match self.own.read(name) {
            Ok(list) => List { entries: list.entries(), modified, ..List::default() },
            Err(error) => List { problem: Some(error.to_string()), ..List::default() },
        }
    }

    fn modified(&self, name: &ListName) -> Option<SystemTime> {
        fs::metadata(self.own.file(name)).and_then(|file| file.modified()).ok()
    }

    fn copy(&self, address: &ListAddress) -> Option<List> {
        let (first, text) = read_copy(&self.file(address)).ok()?;
        let mut parts = first.splitn(3, ' ');
        let updated = format!("{} {}", parts.next()?, parts.next()?).parse().ok()?;
        let version = parts.next().filter(|version| !version.is_empty()).map(str::to_string);
        Some(List { entries: text.as_str().into(), updated: Some(updated), version, ..List::default() })
    }

    fn file(&self, address: &ListAddress) -> PathBuf {
        let name = Sha256::digest(address.to_string());
        self.folder.join(name.iter().take(16).map(|byte| format!("{byte:02x}")).collect::<String>())
    }
}

/// The first line, and the rest.
fn read_copy(file: &Path) -> io::Result<(String, String)> {
    let copy = fs::read_to_string(file)?;
    let (first, text) = copy.split_once('\n').unwrap_or((&copy, ""));
    Ok((first.to_string(), text.to_string()))
}
