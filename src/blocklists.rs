//! Public lists of hosts that serve ads, track people or spread malware. Doorman blocks their hosts for every
//! app and in every profile.

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::time::Instant;

use crate::{Hostname, Invalid, Moment, activity};

/// After a download that failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(600);

/// Where a list comes from. The connection has to be encrypted, so that nobody can change the list on its way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListAddress(String);

/// The hosts on one list.
#[derive(Clone, Debug, Default)]
pub struct Blocklist {
    names: HashSet<Hostname>,
    /// These include every name below them.
    domains: HashSet<Hostname>,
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

/// The lists to use, in a file with one address on each line.
pub struct Subscriptions {
    file: PathBuf,
}

/// What Doorman has of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlocklistStatus {
    pub address: ListAddress,
    pub hosts: usize,
    /// When the server last confirmed or sent it.
    pub updated: Option<Moment>,
    /// Why the last download failed.
    pub problem: Option<String>,
}

impl From<&str> for Blocklist {
    /// Reads a hosts file, a list of domains, or the rules of an ad blocker that are about whole domains. Skips
    /// everything else.
    fn from(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace().take_while(|word| !word.starts_with('#'));
            let Some(first) = words.next() else { continue };
            if first.parse::<IpAddr>().is_ok() {
                list.names.extend(words.filter_map(host)); // such as `0.0.0.0 ads.example.com`
            } else if let Some(rule) = first.strip_prefix("||") {
                list.domains.extend(rule.strip_suffix('^').and_then(host)); // such as `||ads.example.com^`
            } else if words.next().is_none() {
                list.domains.extend(host(first.strip_prefix("*.").unwrap_or(first)));
            }
        }
        list
    }
}

/// A name without a dot, such as localhost, isn't on the internet.
fn host(text: &str) -> Option<Hostname> {
    text.parse().ok().filter(|_| text.contains('.'))
}

impl Blocklist {
    pub fn contains(&self, host: &Hostname) -> bool {
        let with_domains = std::iter::successors(Some(host.as_str()), |name| Some(name.split_once('.')?.1));
        self.names.contains(host) || with_domains.into_iter().any(|name| self.domains.contains(name))
    }

    pub fn len(&self) -> usize {
        self.names.len() + self.domains.len()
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

impl Subscriptions {
    /// The file is next to the rules, such as `/etc/doorman.blocklists`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("blocklists") }
    }

    pub fn list(&self) -> io::Result<Vec<ListAddress>> {
        let parse = |line: &str| {
            let mistake = |_| format!("{}: “{line}” isn't the address of a list", self.file.display());
            line.parse().map_err(|error| io::Error::new(io::ErrorKind::InvalidData, mistake(error)))
        };
        self.read()?.lines().map(str::trim).filter(|line| is_address(line)).map(parse).collect()
    }

    pub fn add(&self, address: &ListAddress) -> io::Result<()> {
        if self.list()?.contains(address) { Ok(()) } else { self.write(format!("{}{address}\n", self.read()?)) }
    }

    /// Says whether it was there.
    pub fn remove(&self, address: &ListAddress) -> io::Result<bool> {
        let is_chosen = self.list()?.contains(address);
        if is_chosen {
            let text = self.read()?;
            let others = text.lines().filter(|line| line.trim() != address.0);
            self.write(others.map(|line| format!("{line}\n")).collect())?;
        }
        Ok(is_chosen)
    }

    fn read(&self) -> io::Result<String> {
        match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            text => text,
        }
    }

    fn write(&self, text: String) -> io::Result<()> {
        let new = self.file.with_extension(format!("new-{}", std::process::id()));
        fs::write(&new, text)?;
        fs::rename(new, &self.file)
    }
}

/// Rather than a comment or a blank line.
fn is_address(line: &str) -> bool {
    !line.is_empty() && !line.starts_with('#')
}

impl BlocklistStatus {
    /// Asks a running firewall about all lists in use.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Vec<Self>> {
        let lists = activity::ask(socket.as_ref(), "blocklists")?;
        Ok(lists.lines().filter_map(|line| line.parse().ok()).collect())
    }
}

/// Asks a running firewall which of these hosts are on a blocklist.
pub fn listed(socket: impl AsRef<Path>, hosts: &[Hostname]) -> io::Result<Vec<Hostname>> {
    let hosts: String = hosts.iter().map(|host| format!(" {host}")).collect();
    let listed = activity::ask(socket.as_ref(), &format!("listed{hosts}"))?;
    Ok(listed.lines().filter_map(|line| line.parse().ok()).collect())
}

/// The lists in use. The folder keeps a copy of each: a line with its time and version, and then its text.
pub(crate) struct Blocklists {
    folder: PathBuf,
    lists: BTreeMap<ListAddress, List>,
}

#[derive(Default)]
struct List {
    hosts: Blocklist,
    updated: Option<Moment>,
    version: Option<String>,
    problem: Option<String>,
    last_failure: Option<Instant>,
}

impl Blocklists {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder, lists: BTreeMap::new() }
    }

    pub(crate) fn contains(&self, host: &Hostname) -> bool {
        self.lists.values().any(|list| list.hosts.contains(host))
    }

    pub(crate) fn status(&self) -> Vec<BlocklistStatus> {
        let status = self.lists.iter().map(|(address, list)| BlocklistStatus {
            address: address.clone(),
            hosts: list.hosts.len(),
            updated: list.updated,
            problem: list.problem.clone(),
        });
        status.collect()
    }

    /// Uses these lists and no others. A new one starts with its copy, if there is one. Says whether anything
    /// has changed.
    pub(crate) fn choose(&mut self, addresses: &[ListAddress]) -> bool {
        let before = self.lists.len();
        self.lists.retain(|address, _| addresses.contains(address));
        let mut has_changed = self.lists.len() < before;
        for address in addresses {
            if !self.lists.contains_key(address) {
                self.lists.insert(address.clone(), self.copy(address).unwrap_or_default());
                has_changed = true;
            }
        }
        has_changed
    }

    /// The lists whose servers have to be asked now, with the versions of the copies.
    pub(crate) fn due(&self, now: Moment) -> Vec<(ListAddress, Option<String>)> {
        let is_due = |list: &List| {
            let is_old = list.updated.is_none_or(|updated| Moment { day: updated.day.next(), ..updated } <= now);
            is_old && list.last_failure.is_none_or(|last| last.elapsed() >= RETRY_INTERVAL)
        };
        let due = self.lists.iter().filter(|(_, list)| is_due(list));
        due.map(|(address, list)| (address.clone(), list.version.clone())).collect()
    }

    /// Takes note of what the server answered.
    pub(crate) fn update(
        &mut self,
        address: &ListAddress,
        answer: io::Result<Download>,
        now: Moment,
    ) -> io::Result<()> {
        let file = self.file(address);
        let Some(list) = self.lists.get_mut(address) else { return Ok(()) };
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
        *list = List { hosts: text.as_str().into(), updated: Some(now), version, ..List::default() };
        fs::create_dir_all(&self.folder)?;
        fs::write(file, copy)
    }

    fn copy(&self, address: &ListAddress) -> Option<List> {
        let (first, text) = read_copy(&self.file(address)).ok()?;
        let mut parts = first.splitn(3, ' ');
        let updated = format!("{} {}", parts.next()?, parts.next()?).parse().ok()?;
        let version = parts.next().filter(|version| !version.is_empty()).map(str::to_string);
        Some(List { hosts: text.as_str().into(), updated: Some(updated), version, ..List::default() })
    }

    fn file(&self, address: &ListAddress) -> PathBuf {
        let name = Sha256::digest(&address.0);
        self.folder.join(name.iter().take(16).map(|byte| format!("{byte:02x}")).collect::<String>())
    }
}

/// The first line, and the rest.
fn read_copy(file: &Path) -> io::Result<(String, String)> {
    let copy = fs::read_to_string(file)?;
    let (first, text) = copy.split_once('\n').unwrap_or((&copy, ""));
    Ok((first.to_string(), text.to_string()))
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

impl FromStr for BlocklistStatus {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let parts: Vec<&str> = text.split('\t').collect();
        let [address, hosts, updated, problem] = parts[..] else { return Err(Invalid) };
        let updated = if updated == "-" { None } else { Some(updated.parse()?) };
        let problem = (problem != "-").then(|| problem.to_string());
        Ok(Self { address: address.parse()?, hosts: hosts.parse().map_err(|_| Invalid)?, updated, problem })
    }
}

impl fmt::Display for BlocklistStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let updated = self.updated.map_or_else(|| "-".to_string(), |updated| updated.to_string());
        let problem = self.problem.as_deref().unwrap_or("-").replace(['\t', '\n'], " ");
        write!(formatter, "{}\t{}\t{updated}\t{problem}", self.address, self.hosts)
    }
}
