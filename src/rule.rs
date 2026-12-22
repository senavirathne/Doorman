use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use crate::{AppPath, Hostname, Invalid, Moment};

/// What happens to a connection. Between equally specific rules, the greater action wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Allow,
    Block,
}

/// An app that wants to reach an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub app: AppPath,
    /// The host the app asked for, if its first bytes say so.
    pub host: Option<Hostname>,
    pub address: SocketAddr,
}

impl Connection {
    /// Whether it stays within the local network, so that it costs no mobile data.
    pub fn is_local(&self) -> bool {
        match self.address.ip() {
            IpAddr::V4(address) => address.is_private() || address.is_link_local(),
            IpAddr::V6(address) => address.is_unique_local() || address.is_unicast_link_local(),
        }
    }
}

/// One line of the rules file, such as `allow /usr/bin/curl example.com:443`. It can end, such as
/// `block /usr/bin/curl * until 2026-12-22 18:00`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub action: Action,
    pub app: App,
    pub destination: Destination,
    pub until: Option<End>,
}

/// When a rule ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// At a time, to the minute.
    At(Moment),
    /// When the app quits.
    Quit,
    /// When the Mac restarts.
    Restart,
}

/// The apps a rule applies to: `*`, or everything at or inside a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Any,
    At(AppPath),
}

/// Where a rule applies: `*`, `example.com`, `*.example.com`, `video*.example.com` or an IP address, with or
/// without a port.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Destination {
    pub host: Host,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Host {
    Any,
    /// A domain and every name below it.
    Domain(Hostname),
    /// Every name with this start and this end, such as `video*.fbcdn.net`.
    Pattern(String, String),
    Name(Hostname),
    Address(IpAddr),
}

impl Rule {
    pub fn matches(&self, connection: &Connection) -> bool {
        self.app.includes(&connection.app) && self.destination.includes(connection)
    }

    /// The rule as arguments of the `doorman` command.
    pub fn words(&self) -> Vec<String> {
        let mut words = vec![self.action.to_string(), self.app.to_string(), self.destination.to_string()];
        if let Some(end) = self.until {
            words.push("until".to_string());
            words.extend(end.to_string().split(' ').map(str::to_string));
        }
        words
    }

    /// How narrow the rule is. One that ends comes on top.
    pub(crate) fn specificity(&self) -> (Specificity, bool) {
        (specificity(&self.app, &self.destination), self.until.is_some())
    }
}

pub(crate) type Specificity = (usize, usize, bool);

/// How narrow a place is: first by host, then by app, then by port.
pub(crate) fn specificity(app: &App, destination: &Destination) -> Specificity {
    let host = match &destination.host {
        Host::Any => 0,
        Host::Domain(domain) => domain.as_str().len(),
        Host::Pattern(start, end) => start.len() + end.len(),
        Host::Name(_) | Host::Address(_) => usize::MAX,
    };
    let app = match app {
        App::Any => 0,
        App::At(path) => path.as_str().len(),
    };
    (host, app, destination.port.is_some())
}

impl App {
    /// What people call the app.
    pub fn name(&self) -> &str {
        match self {
            Self::Any => "Every app",
            Self::At(path) => path.name(),
        }
    }

    pub(crate) fn includes(&self, app: &AppPath) -> bool {
        match self {
            Self::Any => true,
            Self::At(path) => path.contains(app),
        }
    }
}

impl Destination {
    /// Where a connection goes: its host if known, or else its address, and its port.
    pub fn of(connection: &Connection) -> Self {
        let host = match &connection.host {
            Some(name) => Host::Name(name.clone()),
            None => Host::Address(connection.address.ip()),
        };
        Self { host, port: Some(connection.address.port()) }
    }

    pub(crate) fn includes(&self, connection: &Connection) -> bool {
        let host = connection.host.as_ref();
        let host_matches = match &self.host {
            Host::Any => true,
            Host::Domain(domain) => host.is_some_and(|host| host.is_within(domain)),
            Host::Pattern(start, end) => host.is_some_and(|host| {
                host.as_str().strip_prefix(start.as_str()).is_some_and(|rest| rest.ends_with(end.as_str()))
            }),
            Host::Name(name) => host == Some(name),
            Host::Address(address) => *address == connection.address.ip(),
        };
        host_matches && self.port.is_none_or(|port| port == connection.address.port())
    }
}

impl FromStr for Rule {
    type Err = Invalid;

    /// An app's path may hold spaces, so it is everything between the first word and the last.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let is_moment = |text: &str| text.chars().all(|letter| letter.is_ascii_digit() || "-: ".contains(letter));
        let is_end = |text: &str| matches!(text, "quit" | "restart") || is_moment(text);
        let (rule, until) = match text.trim().rsplit_once(" until ") {
            Some((rule, end)) if is_end(end) => (rule, Some(end.parse()?)),
            _ => (text.trim(), None), // the word can be in a path
        };
        let (action, rest) = rule.split_once(char::is_whitespace).ok_or(Invalid)?;
        let (app, destination) = rest.rsplit_once(char::is_whitespace).ok_or(Invalid)?;
        let app = app.trim().parse()?;
        if app == App::Any && until == Some(End::Quit) {
            return Err(Invalid); // which one?
        }
        Ok(Self { action: action.parse()?, app, destination: destination.parse()?, until })
    }
}

impl FromStr for End {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "quit" => Ok(Self::Quit),
            "restart" => Ok(Self::Restart),
            moment => moment.trim().parse().map(Self::At),
        }
    }
}

impl FromStr for Action {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "allow" => Ok(Self::Allow),
            "block" => Ok(Self::Block),
            _ => Err(Invalid),
        }
    }
}

impl FromStr for App {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if text == "*" { Ok(Self::Any) } else { text.parse().map(Self::At) }
    }
}

impl FromStr for Destination {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let Ok(address) = text.parse() {
            return Ok(Self { host: Host::Address(address), port: None });
        }
        if let Ok(address) = text.parse::<SocketAddr>() {
            return Ok(Self { host: Host::Address(address.ip()), port: Some(address.port()) });
        }
        let (host, port) = match text.rsplit_once(':') {
            Some((host, port)) => (host, Some(port.parse().map_err(|_| Invalid)?)),
            None => (text, None),
        };
        let host = match host.split_once('*') {
            None => Host::Name(host.parse()?),
            Some(("", "")) => Host::Any,
            Some(("", domain)) => Host::Domain(domain.strip_prefix('.').ok_or(Invalid)?.parse()?),
            // Without a dot after the star, it could stand for any domain.
            Some((start, end)) if end.contains('.') => {
                let example: Hostname = format!("{start}0{end}").parse()?;
                let (start, end) = example.as_str().split_at(start.len());
                Host::Pattern(start.to_string(), end[1..].to_string())
            }
            Some(_) => return Err(Invalid),
        };
        Ok(Self { host, port })
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.words().join(" "))
    }
}

impl fmt::Display for End {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::At(Moment { day, hour, minute, .. }) => write!(formatter, "{day} {hour:02}:{minute:02}"),
            Self::Quit => formatter.write_str("quit"),
            Self::Restart => formatter.write_str("restart"),
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Allow => "allow",
            Self::Block => "block",
        })
    }
}

impl fmt::Display for App {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Any => formatter.write_str("*"),
            Self::At(path) => path.fmt(formatter),
        }
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match (&self.host, self.port) {
            (Host::Address(address), Some(port)) => SocketAddr::new(*address, port).fmt(formatter),
            (host, Some(port)) => write!(formatter, "{host}:{port}"),
            (host, None) => host.fmt(formatter),
        }
    }
}

impl fmt::Display for Host {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Any => formatter.write_str("*"),
            Self::Domain(domain) => write!(formatter, "*.{domain}"),
            Self::Pattern(start, end) => write!(formatter, "{start}*{end}"),
            Self::Name(name) => name.fmt(formatter),
            Self::Address(address) => address.fmt(formatter),
        }
    }
}
