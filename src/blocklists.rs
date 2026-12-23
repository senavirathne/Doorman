//! Public lists of hosts that serve ads, track people or spread malware. Doorman blocks their hosts for every
//! app and in every profile.

mod coverage;
mod entry;
mod files;
mod in_use;
mod own;

use std::borrow::Borrow;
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

use crate::{App, Connection, Destination, Host, Hostname, Invalid, ListName, Moment, activity};
use entry::{entries, split_comment};

/// The public list of ads, trackers and malware: https://github.com/StevenBlack/hosts
pub(crate) const ADS: &str = "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts";

/// Public lists to choose from, with what is on them.
pub(crate) const SUGGESTIONS: [(&str, &str); 5] = [
    ("Ads, trackers and malware", ADS),
    ("Gambling", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/gambling-only/hosts"),
    ("Adult sites", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/porn-only/hosts"),
    ("Social networks", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/social-only/hosts"),
    ("Fake news", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/fakenews-only/hosts"),
];

pub(crate) fn is_suggested(source: &str) -> bool {
    SUGGESTIONS.iter().any(|(_, address)| *address == source)
}

/// What people call a list, given its address or name.
pub(crate) fn title(source: &str) -> &str {
    SUGGESTIONS.iter().find(|(_, address)| *address == source).map_or(source, |(title, _)| title)
}

/// Where a list comes from. The connection has to be encrypted, so that nobody can change the list on its way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListAddress(String);

/// The entries of a list.
#[derive(Clone, Debug, Default)]
pub struct Blocklist {
    names: HashSet<Hostname>,
    /// These include every name below them.
    domains: HashSet<Hostname>,
    /// All that are about more than just a host.
    others: Vec<Entry>,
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

/// A public list, or one that someone has imported.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ListSource {
    Address(ListAddress),
    Own(ListName),
}

/// What Doorman has of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlocklistStatus {
    pub source: ListSource,
    pub entries: usize,
    /// When the server last confirmed or sent it.
    pub updated: Option<Moment>,
    /// Why Doorman can't read or download it.
    pub problem: Option<String>,
}

impl From<&str> for Blocklist {
    /// Reads a public list, and skips the lines that Doorman can't use. One that starts with a path isn't about a
    /// program: in the rules of ad blockers, that is a part of web addresses.
    fn from(text: &str) -> Self {
        let mut list = Self::default();
        let entries = text.lines().filter_map(|line| entries(split_comment(line).0).ok()).flatten();
        list.extend(entries.filter(|entry| entry.app == App::Any));
        list
    }
}

impl Extend<Entry> for Blocklist {
    fn extend<Entries: IntoIterator<Item = Entry>>(&mut self, entries: Entries) {
        for entry in entries {
            match entry {
                Entry { app: App::Any, destination: Destination { host, port: None }, path: None } => match host {
                    Host::Name(name) => drop(self.names.insert(name)),
                    Host::Domain(domain) => drop(self.domains.insert(domain)),
                    host => self.others.push(Entry {
                        app: App::Any,
                        destination: Destination { host, port: None },
                        path: None,
                    }),
                },
                entry => self.others.push(entry),
            }
        }
    }
}

impl Blocklist {
    /// What the entry that covers a connection is about. None if there is no such entry.
    pub fn find(&self, connection: &Connection, request: Option<&str>) -> Option<Subject> {
        if connection.host.as_ref().is_some_and(|host| self.names.contains(host) || self.has_domain_of(host)) {
            return Some(Subject::Place);
        }
        self.others.iter().filter(|entry| entry.covers(connection, request)).map(Entry::subject).max()
    }

    fn has_domain_of(&self, host: &Hostname) -> bool {
        let mut with_domains = std::iter::successors(Some(host.as_str()), |name| Some(name.split_once('.')?.1));
        with_domains.any(|name| self.domains.contains(name))
    }

    pub fn len(&self) -> usize {
        self.names.len() + self.domains.len() + self.others.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Borrow<str> for Hostname {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl BlocklistStatus {
    /// Asks a running firewall about all lists in use.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Vec<Self>> {
        let lists = activity::ask(socket.as_ref(), "blocklists")?;
        Ok(lists.lines().filter_map(|line| line.parse().ok()).collect())
    }
}

/// Asks a running firewall what the entries are about that cover each of these connections.
pub fn listed(socket: impl AsRef<Path>, connections: &[Connection]) -> io::Result<Vec<Option<Subject>>> {
    /// So many fit in a request.
    const PORTION: usize = 1_000;
    let mut listed = Vec::new();
    for portion in connections.chunks(PORTION) {
        let lines: String = portion.iter().map(|connection| format!("\n{connection}")).collect();
        let answer = activity::ask(socket.as_ref(), &format!("listed{lines}"))?;
        listed.extend(answer.lines().map(|line| line.parse::<Subject>().ok()));
    }
    Ok(listed)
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
        text.parse().map(Self::Address).or_else(|_| text.parse().map(Self::Own))
    }
}

impl fmt::Display for ListSource {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Address(address) => address.fmt(formatter),
            Self::Own(name) => name.fmt(formatter),
        }
    }
}

impl FromStr for BlocklistStatus {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let parts: Vec<&str> = text.split('\t').collect();
        let [source, entries, updated, problem] = parts[..] else { return Err(Invalid) };
        let updated = if updated == "-" { None } else { Some(updated.parse()?) };
        let problem = (problem != "-").then(|| problem.to_string());
        Ok(Self { source: source.parse()?, entries: entries.parse().map_err(|_| Invalid)?, updated, problem })
    }
}

impl fmt::Display for BlocklistStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let updated = self.updated.map_or_else(|| "-".to_string(), |updated| updated.to_string());
        let problem = self.problem.as_deref().unwrap_or("-").replace(['\t', '\n'], " ");
        write!(formatter, "{}\t{}\t{updated}\t{problem}", self.source, self.entries)
    }
}
