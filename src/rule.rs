use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use crate::{AppPath, Hostname, Invalid};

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

/// One line of the rules file, such as `allow /usr/bin/curl example.com:443`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub action: Action,
    pub app: App,
    pub destination: Destination,
}

/// The apps a rule applies to: `*`, or everything at or inside a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Any,
    At(AppPath),
}

/// Where a rule applies: `*`, `example.com`, `*.example.com` or an IP address, with or without a port.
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
    Name(Hostname),
    Address(IpAddr),
}

impl Rule {
    pub fn matches(&self, connection: &Connection) -> bool {
        self.app.includes(&connection.app) && self.destination.includes(connection)
    }

    /// How narrow the rule is: first by host, then by app, then by port.
    pub(crate) fn specificity(&self) -> (usize, usize, bool) {
        let host = match &self.destination.host {
            Host::Any => 0,
            Host::Domain(domain) => domain.as_str().len(),
            Host::Name(_) | Host::Address(_) => usize::MAX,
        };
        let app = match &self.app {
            App::Any => 0,
            App::At(path) => path.as_str().len(),
        };
        (host, app, self.destination.port.is_some())
    }
}

impl App {
    /// What people call the app.
    pub fn name(&self) -> &str {
        match self {
            Self::Any => "Every app",
            Self::At(path) => path.name(),
        }
    }

    fn includes(&self, app: &AppPath) -> bool {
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

    fn includes(&self, connection: &Connection) -> bool {
        let host = connection.host.as_ref();
        let host_matches = match &self.host {
            Host::Any => true,
            Host::Domain(domain) => host.is_some_and(|host| host.is_within(domain)),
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
        let (action, rest) = text.trim().split_once(char::is_whitespace).ok_or(Invalid)?;
        let (app, destination) = rest.rsplit_once(char::is_whitespace).ok_or(Invalid)?;
        Ok(Self { action: action.parse()?, app: app.trim().parse()?, destination: destination.parse()? })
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
        let host = match host.strip_prefix("*.") {
            Some(domain) => Host::Domain(domain.parse()?),
            None if host == "*" => Host::Any,
            None => Host::Name(host.parse()?),
        };
        Ok(Self { host, port })
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} {}", self.action, self.app, self.destination)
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
            Self::Name(name) => name.fmt(formatter),
            Self::Address(address) => address.fmt(formatter),
        }
    }
}
