//! Lists of hosts that serve ads, track people or spread malware. Doorman blocks their hosts for every app and in
//! every profile.

mod coverage;
mod entry;
mod files;
mod in_use;
mod names;
mod own;
mod purpose;
mod version;

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::Path;
use std::str::FromStr;

pub use coverage::{Coverage, LineCoverage};
pub use entry::{Entry, Mistake, Subject};
pub use files::{ListsInUse, OwnLists};
pub(crate) use in_use::{Blocklists, Listed};
pub use own::{LIST_FORMAT, Line, OwnList, format_for_ai};
pub use purpose::{PublicList, Purpose};
pub use version::Difference;

use crate::{App, AppPath, Connection, Day, Host, Hostname, Invalid, ListName, Moment, activity};
use entry::{entries, split_comment};
use names::Names;

/// What people call a list, given its address or name.
pub(crate) fn title(source: &str) -> String {
    match Purpose::of(source) {
        Some((purpose, list)) => format!("{purpose} ({})", list.name),
        None => source.to_string(),
    }
}

/// Where a list comes from. The connection has to be encrypted, so that nobody can change the list on its way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListAddress(String);

/// The entries of a list.
#[derive(Clone, Debug, Default)]
pub struct Blocklist {
    names: Names,
    /// These include every name below them.
    domains: Names,
    /// All that are about more than just a host.
    others: Vec<Entry>,
    /// Those of them that are about everything that a program does.
    programs: Vec<App>,
}

/// What a server answers when Doorman asks for a list.
pub enum Download {
    /// It is still the version that Doorman has.
    Unchanged,
    New {
        text: String,
        version: Option<String>,
    },
}

/// Where to find what to block.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ListSource {
    /// The public lists that someone has chosen for this.
    Purpose(Purpose),
    /// A public list.
    Address(ListAddress),
    /// One that someone has imported.
    Own(ListName),
}

/// What Doorman has of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlocklistStatus {
    pub source: ListSource,
    /// Those for a purpose are without duplicates.
    pub entries: usize,
    /// When the server last confirmed or sent it.
    pub updated: Option<Moment>,
    /// When its authors last changed what is on it.
    pub changed: Option<Day>,
    /// What that has changed. None for the first version that Doorman has got.
    pub difference: Option<Difference>,
    /// Whether Doorman is asking the server for it, or is about to.
    pub waits: bool,
    /// Why Doorman can't read or download it.
    pub problem: Option<String>,
}

impl From<&str> for Blocklist {
    /// Reads a public list, and skips the lines that Doorman can't use. One that starts with a path isn't about a
    /// program: in the rules of ad blockers, that is a part of web addresses.
    fn from(text: &str) -> Self {
        let entries = text.lines().filter_map(|line| entries(split_comment(line).0).ok()).flatten();
        entries.filter(|entry| entry.app == App::Any).collect()
    }
}

impl FromIterator<Entry> for Blocklist {
    fn from_iter<Entries: IntoIterator<Item = Entry>>(entries: Entries) -> Self {
        // At once one text for all of them, because hundreds of thousands of small ones take a lot of memory.
        let (mut names, mut domains, mut others) = (String::new(), String::new(), Vec::new());
        for entry in entries {
            let is_about_a_host = entry.app == App::Any && entry.destination.port.is_none() && entry.path.is_none();
            match &entry.destination.host {
                Host::Name(name) if is_about_a_host => names += &format!("{name}\n"),
                Host::Domain(domain) if is_about_a_host => domains += &format!("{domain}\n"),
                _ => others.push(entry),
            }
        }
        let programs = others.iter().filter(|entry| entry.subject() == Subject::Program);
        Self {
            programs: programs.map(|entry| entry.app.clone()).collect(),
            names: names.into(),
            domains: domains.into(),
            others,
        }
    }
}

impl Blocklist {
    /// What the entry that covers a connection is about. None if there is no such entry.
    pub fn find(&self, connection: &Connection, request: Option<&str>) -> Option<Subject> {
        let has = |host: &Hostname| self.names.contains(host.as_str()) || self.has_domain_of(host);
        if connection.host.as_ref().is_some_and(has) {
            return Some(Subject::Place);
        }
        self.others.iter().filter(|entry| entry.covers(connection, request)).map(Entry::subject).max()
    }

    /// Whether it is about everything that the program does.
    pub(crate) fn has_program(&self, program: &AppPath) -> bool {
        self.programs.iter().any(|app| app.includes(program))
    }

    pub(crate) fn has_programs(&self) -> bool {
        !self.programs.is_empty()
    }

    fn has_domain_of(&self, host: &Hostname) -> bool {
        self.domains.contains(host.as_str()) || parents(host.as_str()).any(|domain| self.domains.contains(domain))
    }

    /// How many entries these lists have together. Duplicates don't count, and neither does a name that is below a
    /// domain on one of the lists.
    pub(crate) fn count_together(lists: &[impl AsRef<Self>]) -> usize {
        let lists = || lists.iter().map(AsRef::as_ref);
        let domains: HashSet<&str> = lists().flat_map(|list| list.domains.iter()).collect();
        let is_below = |name: &&str| parents(name).any(|domain| domains.contains(domain));
        let names = lists().flat_map(|list| list.names.iter()).filter(|name| !domains.contains(name));
        let names: HashSet<&str> = names.filter(|name| !is_below(name)).collect();
        let others: HashSet<String> = lists().flat_map(|list| &list.others).map(|entry| format!("{entry:?}")).collect();
        domains.iter().filter(|domain| !is_below(domain)).count() + names.len() + others.len()
    }

    pub fn len(&self) -> usize {
        self.names.len() + self.domains.len() + self.others.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Such as `example.com` and `com` for `www.example.com`.
fn parents(name: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(name.split_once('.'), |(_, domain)| domain.split_once('.')).map(|(_, domain)| domain)
}

impl BlocklistStatus {
    /// Asks a running firewall about all lists in use.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Vec<Self>> {
        let lists = activity::ask(socket.as_ref(), "blocklists")?;
        Ok(lists.lines().filter_map(|line| line.parse().ok()).collect())
    }

    /// Has a running firewall ask the servers for new versions, rather than once a week. It says afterwards what has
    /// changed.
    pub fn update(socket: impl AsRef<Path>) -> io::Result<()> {
        activity::ask(socket.as_ref(), "update-blocklists").map(drop)
    }
}

/// The host or the addresses that an entry without anything else is about.
pub(crate) fn place(entry: &str) -> Option<Host> {
    if entry.contains(char::is_whitespace) || AppPath::is_begun_by(entry) {
        return None;
    }
    entries(entry).ok()?.into_iter().find(|entry| entry.path.is_none()).map(|entry| entry.destination.host)
}

/// Asks a running firewall what the entries are about that cover each of these connections.
pub fn listed(socket: impl AsRef<Path>, connections: &[Connection]) -> io::Result<Vec<Option<Subject>>> {
    /// So many fit in a request.
    const PORTION: usize = 1_000;
    let mut listed = Vec::new();
    for portion in connections.chunks(PORTION) {
        let lines: String = portion.iter().map(|connection| format!("\n{connection}")).collect();
        let answer = activity::ask(socket.as_ref(), &format!("listed {}{lines}", portion.len()))?;
        listed.extend(answer.lines().map(|line| line.parse::<Subject>().ok()));
    }
    Ok(listed)
}

impl ListSource {
    /// What Doorman uses it for, unless someone has added the list.
    pub(crate) fn purpose(&self) -> Option<Purpose> {
        match self {
            Self::Purpose(purpose) => Some(*purpose),
            Self::Address(address) => Purpose::of(&address.0).map(|(purpose, _)| purpose),
            Self::Own(_) => None,
        }
    }

    /// The lists to use as long as nobody has chosen others.
    fn usual(&self) -> Vec<Self> {
        let Self::Purpose(purpose) = self else { return vec![self.clone()] };
        let usual = purpose.lists().iter().filter(|list| list.is_usual);
        usual.map(|list| Self::Address(ListAddress(list.address.to_string()))).collect()
    }
}

impl FromStr for ListAddress {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let is_written_well = !text.contains(|letter: char| letter.is_whitespace() || letter.is_control());
        let host = text.strip_prefix("https://").and_then(|rest| rest.split(['/', '?']).next());
        let has_host = host.is_some_and(|host| host.parse::<Hostname>().is_ok());
        if is_written_well && has_host { Ok(Self(text.to_string())) } else { Err(Invalid) }
    }
}

impl fmt::Display for ListAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for ListSource {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let public = text.parse().map(Self::Address).or_else(|_| text.parse().map(Self::Purpose));
        public.or_else(|_| text.parse().map(Self::Own))
    }
}

impl fmt::Display for ListSource {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Purpose(purpose) => purpose.fmt(formatter),
            Self::Address(address) => address.fmt(formatter),
            Self::Own(name) => name.fmt(formatter),
        }
    }
}

impl FromStr for BlocklistStatus {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        fn optional<Value: FromStr>(text: &str) -> Result<Option<Value>, Invalid> {
            if text == "-" { Ok(None) } else { text.parse().map(Some).map_err(|_| Invalid) }
        }
        let parts: Vec<&str> = text.split('\t').collect();
        let [source, entries, updated, changed, difference, waits, problem] = parts[..] else { return Err(Invalid) };
        Ok(Self {
            source: source.parse()?,
            entries: entries.parse().map_err(|_| Invalid)?,
            updated: optional(updated)?,
            changed: optional(changed)?,
            difference: optional(difference)?,
            waits: waits == "waits",
            problem: optional(problem)?,
        })
    }
}

impl fmt::Display for BlocklistStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        fn or_dash(value: Option<&impl ToString>) -> String {
            value.map_or("-".to_string(), ToString::to_string)
        }
        let Self { source, entries, updated, changed, difference, waits, problem } = self;
        let [updated, changed] = [or_dash(updated.as_ref()), or_dash(changed.as_ref())];
        let (difference, waits) = (or_dash(difference.as_ref()), if *waits { "waits" } else { "-" });
        let problem = or_dash(problem.as_ref()).replace(['\t', '\n'], " ");
        write!(formatter, "{source}\t{entries}\t{updated}\t{changed}\t{difference}\t{waits}\t{problem}")
    }
}
