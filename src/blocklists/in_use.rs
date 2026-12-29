//! The lists that the firewall uses. It keeps the public ones up to date.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::time::Instant;

use super::version::{Version, day_of};
use super::{Blocklist, BlocklistStatus, Download, ListAddress, ListSource, OwnLists, Purpose, Subject};
use crate::files::replace;
use crate::{AppPath, Connection, ListName, Moment};

/// Large lists change every day, and each new version costs data.
const MINUTES_BETWEEN_UPDATES: u32 = 7 * 24 * 60;
/// After a download that failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(600);

/// The folder keeps a copy of each public list: a line about its version, and then its text. Reading the lists takes a
/// moment. Apps can go on connecting meanwhile, so nothing here holds a lock for long.
pub(crate) struct Blocklists {
    folder: PathBuf,
    own: OwnLists,
    lists: Mutex<BTreeMap<ListSource, List>>,
    purposes: Mutex<BTreeMap<Purpose, Together>>,
}

/// The lists for a purpose, and how many entries they have together.
#[derive(Clone)]
struct Together {
    lists: Vec<Arc<Blocklist>>,
    entries: usize,
}

/// What a list has against a connection.
pub(crate) struct Listed {
    pub subject: Subject,
    pub list: String,
}

#[derive(Default)]
struct List {
    entries: Arc<Blocklist>,
    /// None for an imported list, and until there is a copy.
    version: Option<Version>,
    /// Whether Doorman is asking the server, or is about to.
    waits: bool,
    problem: Option<String>,
    last_failure: Option<Instant>,
    /// Of the file, if it is an imported list. That can change at any time.
    modified: Option<SystemTime>,
}

impl Blocklists {
    pub(crate) fn new(folder: PathBuf, own: OwnLists) -> Self {
        Self { folder, own, lists: Mutex::default(), purposes: Mutex::default() }
    }

    /// The request is the web address without its host, if that is known.
    pub(crate) fn find(&self, connection: &Connection, request: Option<&str>) -> Option<Listed> {
        let lists = self.lists.lock().unwrap();
        let found = lists.iter().filter_map(|(source, list)| Some((list.entries.find(connection, request)?, source)));
        found.max_by_key(|(subject, _)| *subject).map(|(subject, source)| Listed { subject, list: source.to_string() })
    }

    /// Whether one of the lists is about everything that the program does.
    pub(crate) fn have_program(&self, program: &AppPath) -> bool {
        self.lists.lock().unwrap().values().any(|list| list.entries.has_program(program))
    }

    pub(crate) fn have_programs(&self) -> bool {
        self.lists.lock().unwrap().values().any(|list| list.entries.has_programs())
    }

    /// First each purpose, and then each list.
    pub(crate) fn status(&self) -> Vec<BlocklistStatus> {
        let lists = self.lists.lock().unwrap();
        let of_list = |(source, list): (&ListSource, &List)| {
            let version = list.version.clone();
            BlocklistStatus {
                source: source.clone(),
                entries: list.entries.len(),
                updated: version.as_ref().map(|version| version.updated),
                changed: version.as_ref().and_then(|version| version.changed),
                difference: version.and_then(|version| version.difference),
                waits: list.waits,
                problem: list.problem.clone(),
            }
        };
        let of_purpose = |(purpose, Together { entries, .. }): (&Purpose, &Together)| {
            let is_part = |(source, _): &(&ListSource, &List)| source.purpose() == Some(*purpose);
            let problem = lists.iter().filter(is_part).find_map(|(_, list)| list.problem.clone());
            BlocklistStatus {
                source: ListSource::Purpose(*purpose),
                entries: *entries,
                updated: None,
                changed: None,
                difference: None,
                waits: lists.iter().filter(is_part).any(|(_, list)| list.waits),
                problem: problem.filter(|_| *entries == 0), // the others still work
            }
        };
        let purposes = self.purposes.lock().unwrap();
        purposes.iter().map(of_purpose).chain(lists.iter().map(of_list)).collect()
    }

    /// Uses these lists and no others, with the latest changes of the imported ones. A public one starts with its
    /// copy, if there is one. Says whether anything has changed.
    pub(crate) fn choose(&self, sources: &[ListSource]) -> bool {
        let (wanted, mut has_changed) = {
            let mut lists = self.lists.lock().unwrap();
            let before = lists.len();
            lists.retain(|source, _| sources.contains(source));
            let is_wanted = |source: &&ListSource| match (source, lists.get(source)) {
                (_, None) => true,
                (ListSource::Own(name), Some(list)) => list.modified.is_none() || list.modified != self.modified(name),
                _ => false,
            };
            let wanted: Vec<&ListSource> = sources.iter().filter(is_wanted).collect();
            (wanted, lists.len() < before)
        };
        for source in wanted {
            let list = match source {
                ListSource::Address(address) => self.copy(address).unwrap_or_default(),
                ListSource::Own(name) => self.own_list(name),
                ListSource::Purpose(_) => continue, // the file has its addresses
            };
            let mut lists = self.lists.lock().unwrap();
            let is_same = lists.get(source).is_some_and(|old| old.problem.is_some() && old.problem == list.problem);
            has_changed |= !is_same;
            lists.insert(source.clone(), list);
        }
        if has_changed {
            self.count();
        }
        has_changed
    }

    /// Has the next `due` name every public list.
    pub(crate) fn ask_again(&self) {
        let mut lists = self.lists.lock().unwrap();
        let public = lists.iter_mut().filter(|(source, _)| matches!(source, ListSource::Address(_)));
        public.for_each(|(_, list)| list.waits = true);
    }

    /// The lists whose servers have to be asked now, with the versions of the copies. Without a time, these are only the
    /// ones that someone has asked for.
    pub(crate) fn due(&self, now: Option<Moment>) -> Vec<(ListAddress, Option<String>)> {
        let is_due = |list: &List, now: Moment| {
            let version = list.version.as_ref();
            let is_old = version.is_none_or(|version| version.updated.in_minutes(MINUTES_BETWEEN_UPDATES) <= now);
            is_old && list.last_failure.is_none_or(|last| last.elapsed() >= RETRY_INTERVAL)
        };
        let mut due = Vec::new();
        for (source, list) in &mut *self.lists.lock().unwrap() {
            let ListSource::Address(address) = source else { continue };
            list.waits |= now.is_some_and(|now| is_due(list, now));
            if list.waits {
                due.push((address.clone(), list.version.as_ref().and_then(|version| version.tag.clone())));
            }
        }
        due
    }

    /// Takes note of what the server answered.
    pub(crate) fn update(&self, address: &ListAddress, answer: io::Result<Download>, now: Moment) -> io::Result<()> {
        let source = ListSource::Address(address.clone());
        let result = answer.and_then(|answer| self.save(address, answer, now));
        let list = match &result {
            Ok(list) => List { entries: list.entries.clone(), version: list.version.clone(), ..List::default() },
            Err(problem) => {
                if let Some(list) = self.lists.lock().unwrap().get_mut(&source) {
                    (list.waits, list.problem) = (false, Some(problem.to_string()));
                    list.last_failure = Some(Instant::now());
                }
                return result.map(drop);
            }
        };
        // Someone can have switched it off meanwhile.
        if let Some(old) = self.lists.lock().unwrap().get_mut(&source) {
            *old = list;
        }
        self.count();
        Ok(())
    }

    /// Changes the copy, and reads the list from it.
    fn save(&self, address: &ListAddress, answer: Download, now: Moment) -> io::Result<List> {
        let before = self.read_copy(address);
        let (version, text) = match (answer, before) {
            (Download::Unchanged, before) => {
                let (version, text) = before?;
                (Version { updated: now, ..version }, text)
            }
            (Download::New { text, version }, before) => {
                let before = before.as_ref().ok().map(|(version, text)| (version, text.as_str()));
                (Version::new(&text, version, now, before), text)
            }
        };
        fs::create_dir_all(&self.folder)?;
        replace(&self.file(address), &format!("{version}\n{text}"))?;
        Ok(List { entries: Arc::new(text.as_str().into()), version: Some(version), ..List::default() })
    }

    /// Counts the entries for each purpose, if its lists have changed.
    fn count(&self) {
        let mut purposes = BTreeMap::<Purpose, Vec<Arc<Blocklist>>>::new();
        for (source, list) in &*self.lists.lock().unwrap() {
            if let Some(purpose) = source.purpose() {
                purposes.entry(purpose).or_default().push(list.entries.clone());
            }
        }
        let before = self.purposes.lock().unwrap().clone();
        let count = |(purpose, lists): (Purpose, Vec<Arc<Blocklist>>)| {
            let is_same = |old: &&Together| {
                old.lists.len() == lists.len() && old.lists.iter().zip(&lists).all(|(old, new)| Arc::ptr_eq(old, new))
            };
            let known = before.get(&purpose).filter(is_same).map(|old| old.entries);
            let entries = known.unwrap_or_else(|| Blocklist::count_together(&lists));
            (purpose, Together { lists, entries })
        };
        let counted = purposes.into_iter().map(count).collect();
        *self.purposes.lock().unwrap() = counted;
    }

    fn own_list(&self, name: &ListName) -> List {
        let modified = self.modified(name); // before reading, so that no change goes unnoticed
        match self.own.read(name) {
            Ok(list) => List { entries: Arc::new(list.entries()), modified, ..List::default() },
            Err(error) => List { problem: Some(error.to_string()), ..List::default() },
        }
    }

    fn modified(&self, name: &ListName) -> Option<SystemTime> {
        fs::metadata(self.own.file(name)).and_then(|file| file.modified()).ok()
    }

    fn copy(&self, address: &ListAddress) -> Option<List> {
        let (version, text) = self.read_copy(address).ok()?;
        Some(List { entries: Arc::new(text.as_str().into()), version: Some(version), ..List::default() })
    }

    fn read_copy(&self, address: &ListAddress) -> io::Result<(Version, String)> {
        let copy = fs::read_to_string(self.file(address))?;
        let (first, text) = copy.split_once('\n').unwrap_or((&copy, ""));
        let mut version: Version = first.parse().map_err(io::Error::other)?;
        version.changed = version.changed.or_else(|| day_of(text)); // Doorman 0.3 didn't note it
        Ok((version, text.to_string()))
    }

    fn file(&self, address: &ListAddress) -> PathBuf {
        let name = Sha256::digest(address.to_string());
        self.folder.join(name.iter().take(16).map(|byte| format!("{byte:02x}")).collect::<String>())
    }
}
