//! What a line of a list blocks. Doorman reads its own format, hosts files, lists of domains, and the rules of ad
//! blockers that are about whole domains.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use crate::{App, AppPath, Connection, Destination, Host, Hostname, Invalid, Pattern};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub app: App,
    pub destination: Destination,
    /// Of the web address. Only plain HTTP shows it.
    pub path: Option<Pattern>,
}

/// What an entry is about. That says which rules come before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    /// Everything that a program does.
    Program,
    /// A host, an address or a port.
    Place,
}

/// Why Doorman can't use a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mistake {
    NotUnderstood,
    /// It names the path of an address with HTTPS on this host.
    HiddenPath(String),
    Everything,
}

impl Entry {
    /// The request is the web address without its host, if that is known.
    pub fn covers(&self, connection: &Connection, request: Option<&str>) -> bool {
        let has_path = self.path.as_ref().is_none_or(|path| {
            request.is_some_and(|request| {
                path.matches(request) || request.split_once('?').is_some_and(|(page, _)| path.matches(page))
            })
        });
        has_path && self.app.includes(&connection.app) && self.destination.includes(connection)
    }

    pub fn subject(&self) -> Subject {
        let is_about_a_program = self.app != App::Any && self.destination.host == Host::Any && self.path.is_none();
        if is_about_a_program { Subject::Program } else { Subject::Place }
    }

    fn for_every_app(destination: Destination) -> Self {
        Self { app: App::Any, destination, path: None }
    }
}

/// What is before the comment, and the comment. That starts at a `#` or `;` after a space, or at the start. The rules
/// of ad blockers have whole lines with a `!` instead.
pub(super) fn split_comment(line: &str) -> (&str, &str) {
    if let Some(comment) = line.strip_prefix('!') {
        return ("", comment.trim());
    }
    let is_start = |(at, _): &(usize, &str)| *at == 0 || line[..*at].ends_with([' ', '\t']);
    let at = line.match_indices(['#', ';']).find(is_start).map_or(line.len(), |(at, _)| at);
    (line[..at].trim(), line[at..].trim_start_matches(['#', ';']).trim())
}

/// Reads a line without its comment. A line of a hosts file can have several entries.
pub(super) fn entries(line: &str) -> Result<Vec<Entry>, Mistake> {
    // Someone who knows Doorman's rules may write them, and an AI may answer with bullet points.
    let line = line.strip_prefix("- ").unwrap_or(line).trim_matches('`');
    let line = line.strip_prefix("block ").unwrap_or(line).trim();
    let words: Vec<&str> = line.split_whitespace().collect();
    let entry = match words[..] {
        [address, ref hosts @ ..] if !hosts.is_empty() && address.parse::<IpAddr>().is_ok() => {
            let hosts = hosts.iter().filter_map(|host| on_the_internet(host));
            let entry = |host| Entry::for_every_app(Destination { host: Host::Name(host), port: None });
            return Ok(hosts.map(entry).collect()); // such as `0.0.0.0 ads.example.com`
        }
        [_, ..] if AppPath::is_begun_by(line) => about_a_program(line)?,
        [place] | ["*", place] => about_a_place(place)?,
        _ => return Err(Mistake::NotUnderstood),
    };
    let covers_all = |host: &Host| match host {
        Host::Any => entry.destination.port.is_none(),
        Host::Pattern(pattern) => pattern.as_str().bytes().all(|byte| matches!(byte, b'*' | b'.')),
        Host::Range(range) => range.is_everything(),
        _ => false,
    };
    let is_everything = entry.app == App::Any && entry.path.is_none() && covers_all(&entry.destination.host);
    if is_everything { Err(Mistake::Everything) } else { Ok(vec![entry]) }
}

/// Such as `/Applications/Google Chrome.app *.example.com`. The path can have spaces.
fn about_a_program(line: &str) -> Result<Entry, Mistake> {
    let app = |path: &str| path.trim().parse::<App>().map_err(|_| Mistake::NotUnderstood);
    let (path, place) = line.rsplit_once(char::is_whitespace).unwrap_or((line, "*"));
    let everything = Destination { host: Host::Any, port: None };
    // Everything there is in an app, so this is the rest of its path rather than a site below .app.
    let is_bundle = path.contains("/Applications/") && !path.contains(".app") && place.ends_with(".app");
    let is_path = is_bundle || place.contains('\\') || !path.contains(".exe") && place.ends_with(".exe");
    match place {
        _ if is_path => Ok(Entry { app: app(line)?, destination: everything, path: None }),
        "*" => Ok(Entry { app: app(path)?, destination: everything, path: None }),
        _ => Ok(Entry { app: app(path)?, ..about_a_place(place)? }),
    }
}

fn about_a_place(text: &str) -> Result<Entry, Mistake> {
    if let Some(rule) = text.strip_prefix("||") {
        let domain = rule.strip_suffix('^').filter(|domain| !domain.contains('/'));
        return about_a_place(domain.ok_or(Mistake::NotUnderstood)?);
    }
    if let Ok(host @ Host::Range(_)) = text.parse() {
        return Ok(Entry::for_every_app(Destination { host, port: None }));
    }
    let (scheme, rest) = text.split_once("://").unwrap_or(("http", text));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let destination = destination(host).ok_or(Mistake::NotUnderstood)?;
    match (scheme, path) {
        ("http" | "https" | "*", "" | "/" | "/*") => Ok(Entry::for_every_app(destination)),
        ("http" | "*", path) => Ok(Entry { path: Some(Pattern::new(path)), ..Entry::for_every_app(destination) }),
        ("https", _) => Err(Mistake::HiddenPath(host.to_string())),
        _ => Err(Mistake::NotUnderstood),
    }
}

/// On a list, a host stands for the names below it too.
fn destination(text: &str) -> Option<Destination> {
    let text = text.strip_suffix(":*").unwrap_or(text);
    let destination: Destination = text.parse().ok()?;
    let host = match destination.host {
        Host::Calls => return None, // a list is about places
        Host::Name(name) => Host::Domain(on_the_internet(name.as_str())?),
        host => host,
    };
    Some(Destination { host, ..destination })
}

/// Rather than a word such as `localhost`, or a number such as `1.0`.
fn on_the_internet(text: &str) -> Option<Hostname> {
    let (_, last) = text.trim_end_matches('.').rsplit_once('.')?;
    let is_top_level = last.len() > 1 && last.contains(|letter: char| letter.is_ascii_alphabetic());
    text.parse().ok().filter(|_| is_top_level)
}

impl FromStr for Subject {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "program" => Ok(Self::Program),
            "place" => Ok(Self::Place),
            _ => Err(Invalid),
        }
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Program => "program",
            Self::Place => "place",
        })
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NotUnderstood => formatter.write_str("Doorman doesn’t understand this."),
            Self::HiddenPath(host) => {
                write!(formatter, "HTTPS hides everything after the host. To block the whole site, write {host}.")
            }
            Self::Everything => formatter.write_str("This would block every connection."),
        }
    }
}
