use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::LazyLock;

use crate::{AppPath, Hostname, Invalid, Moment, Pattern, Site, data_use};

const SITE: &str = "site:";
const CALLS: &str = "calls";

/// What happens to a connection. Between equally specific rules, the greater action wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Allow,
    Block,
}

/// An app that wants to reach an address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Connection {
    pub app: AppPath,
    /// The host the app asked for, if its first bytes say so.
    pub host: Option<Hostname>,
    pub address: SocketAddr,
    /// Whether it carries a call, or a game or something else over UDP.
    pub is_call: bool,
}

impl Connection {
    /// Whether it stays within the local network, so that it costs no mobile data.
    pub fn is_local(&self) -> bool {
        is_local(self.address.ip())
    }
}

/// The own network, and groups of devices nearby. Data to them costs no mobile data.
pub const LOCAL_NETWORKS: [&str; 9] = [
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "224.0.0.0/4",
    "255.255.255.255/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

pub(crate) fn is_local(address: IpAddr) -> bool {
    static RANGES: LazyLock<Vec<Range>> =
        LazyLock::new(|| LOCAL_NETWORKS.iter().map(|network| network.parse().expect("a range of addresses")).collect());
    RANGES.iter().any(|range| range.contains(address))
}

/// One line with tabs between its parts, and a dash for an unknown host.
impl fmt::Display for Connection {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let host = self.host.as_ref().map_or("-", Hostname::as_str);
        write!(formatter, "{}\t{host}\t{}", self.app, self.address)?;
        if self.is_call { write!(formatter, "\t{CALLS}") } else { Ok(()) }
    }
}

impl FromStr for Connection {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let parts: Vec<&str> = text.split('\t').collect();
        let (app, host, address, is_call) = match parts[..] {
            [app, host, address] => (app, host, address, false),
            [app, host, address, CALLS] => (app, host, address, true),
            _ => return Err(Invalid),
        };
        let host = if host == "-" { None } else { Some(host.parse()?) };
        Ok(Self { app: app.parse()?, host, address: address.parse().map_err(|_| Invalid)?, is_call })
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

/// The apps a rule applies to: `*`, or everything at or inside a path such as `/Applications/Slack.app` or
/// `/Applications/Adobe*`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum App {
    Any,
    At(AppPath),
    Pattern(Pattern),
}

/// Where a rule applies: `*`, `example.com`, `*.example.com`, `video*.example.com` or an IP address, with or
/// without a port. Or a whole site, such as `site:facebook.com`, or `calls`, wherever they go.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Destination {
    pub host: Host,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Host {
    Any,
    /// Calls, games and everything else over UDP. An app's messages go on without them.
    Calls,
    /// With all of its hosts, such as those at `fbcdn.net`.
    Site(Site),
    /// A domain and every name below it.
    Domain(Hostname),
    /// Such as `video*.fbcdn.net`.
    Pattern(Pattern),
    Name(Hostname),
    Address(IpAddr),
    Range(Range),
}

/// The addresses with the same start, such as `203.0.113.0/24`, which is also `203.0.113.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Range {
    start: IpAddr,
    /// How many bits they share.
    length: u8,
}

impl Range {
    /// None if an address doesn't have so many bits.
    pub fn new(address: IpAddr, length: u8) -> Option<Self> {
        let start = match address {
            IpAddr::V4(address) if length <= 32 => {
                let others = u32::MAX.checked_shr(length.into()).unwrap_or_default();
                IpAddr::from((u32::from(address) & !others).to_be_bytes())
            }
            IpAddr::V6(address) if length <= 128 => {
                let others = u128::MAX.checked_shr(length.into()).unwrap_or_default();
                IpAddr::from((u128::from(address) & !others).to_be_bytes())
            }
            _ => return None,
        };
        Some(Self { start, length })
    }

    /// Its first address.
    pub fn start(&self) -> IpAddr {
        self.start
    }

    pub(crate) fn is_everything(&self) -> bool {
        self.length == 0
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.start.is_ipv4() && Self::new(address, self.length) == Some(*self)
    }
}

impl fmt::Display for Range {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}/{}", self.start, self.length)
    }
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
        Host::Site(_) => 1,
        Host::Domain(domain) => domain.as_str().len(),
        Host::Pattern(pattern) => pattern.specificity(),
        Host::Range(range) => range.length.into(),
        // Otherwise a rule that allows the local network would let calls through to a phone there.
        Host::Name(_) | Host::Address(_) | Host::Calls => usize::MAX,
    };
    let app = match app {
        App::Any => 0,
        App::At(path) => path.as_str().len(),
        App::Pattern(pattern) => pattern.specificity(),
    };
    (host, app, destination.port.is_some())
}

impl App {
    /// Follows symbolic links, such as those in Homebrew's bin folder, because macOS reports the real path.
    pub fn real(self) -> Self {
        if let Self::At(path) = self { Self::At(path.real()) } else { self }
    }

    /// What people call the app.
    pub fn name(&self) -> &str {
        match self {
            Self::Any => "Every app",
            Self::At(path) => path.name(),
            Self::Pattern(pattern) => pattern.as_str(),
        }
    }

    pub(crate) fn includes(&self, app: &AppPath) -> bool {
        match self {
            Self::Any => true,
            Self::At(path) => path.contains(app),
            Self::Pattern(pattern) => {
                let mut folders = std::iter::successors(Some(app.as_str()), |path| Some(path.rsplit_once('/')?.0));
                folders.any(|path| pattern.matches(path))
            }
        }
    }
}

impl Host {
    /// Whether something with this name belongs to it.
    pub fn has(&self, name: &Hostname) -> bool {
        match self {
            Self::Any => true,
            Self::Site(site) => Site::of(name) == *site,
            Self::Domain(domain) => name.is_within(domain),
            Self::Pattern(pattern) => pattern.matches(name.as_str()),
            Self::Name(own) => own == name,
            Self::Address(_) | Self::Range(_) | Self::Calls => false,
        }
    }

    /// An error if it can't exist, so that nobody relies on a rule for it. Files can have such a host from older versions.
    pub(crate) fn check(&self) -> Result<(), String> {
        let can_exist = match self {
            Self::Any | Self::Calls | Self::Address(_) | Self::Range(_) => true,
            Self::Site(site) => site.home.can_exist(),
            Self::Domain(name) | Self::Name(name) => name.can_exist(),
            // The star can stand for letters.
            Self::Pattern(pattern) => {
                pattern.as_str().replace('*', "a").parse().is_ok_and(|name: Hostname| name.can_exist())
            }
        };
        if can_exist {
            return Ok(());
        }
        let advice = "Write a name such as example.com, or an address such as 203.0.113.7.";
        Err(format!("There can’t be a host {self}. {advice}"))
    }

    /// Whether another one belongs to it, which is the name of a connection's host, or else its address.
    pub(crate) fn covers(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Any, _) => true,
            (Self::Address(own), Self::Address(address)) => own == address,
            (Self::Range(range), Self::Address(address)) => range.contains(*address),
            (own, Self::Name(name)) => own.has(name),
            _ => false,
        }
    }

    /// What people call it, such as `YouTube`.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Site(site) => site.name.clone(),
            Self::Calls => data_use::CALLS.to_string(),
            host => host.to_string(),
        }
    }
}

impl Destination {
    pub const EVERYTHING: Self = Self { host: Host::Any, port: None };
    pub const CALLS: Self = Self { host: Host::Calls, port: None };

    /// What people call it, such as `YouTube`.
    pub(crate) fn label(&self) -> String {
        if self.port.is_none() { self.host.label() } else { self.to_string() }
    }

    /// For what is about a speed. Most calls don't pass through Doorman, so it can only stop them.
    pub(crate) fn but_calls(self) -> Result<Self, Invalid> {
        if self == Self::CALLS { Err(Invalid) } else { Ok(self) }
    }

    /// An error if it can't exist, as with `Host::check`.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.port == Some(0) {
            return Err(format!("There is no port 0. Write one from 1 to 65535, such as {}:443.", self.host));
        }
        self.host.check()
    }

    /// Where a connection goes: its host if known, or else its address, and its port.
    pub fn of(connection: &Connection) -> Self {
        let host = match &connection.host {
            Some(name) => Host::Name(name.clone()),
            None => Host::Address(connection.address.ip()),
        };
        Self { host, port: Some(connection.address.port()) }
    }

    pub(crate) fn includes(&self, connection: &Connection) -> bool {
        let host_matches = match &self.host {
            Host::Any => true,
            Host::Calls => connection.is_call,
            // The window asks about hosts whose address it doesn't know.
            Host::Range(range) => !connection.address.ip().is_unspecified() && range.contains(connection.address.ip()),
            Host::Address(address) => *address == connection.address.ip(),
            host => connection.host.as_ref().is_some_and(|name| host.has(name)),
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
        let destination = destination.parse()?;
        // Which one should quit? And VPNs and the Mac's clock use UDP too.
        if app == App::Any && (until == Some(End::Quit) || destination == Destination::CALLS) {
            return Err(Invalid);
        }
        Ok(Self { action: action.parse()?, app, destination, until })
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
        let path = || text.parse::<AppPath>();
        match text {
            "*" => Ok(Self::Any),
            _ if text.contains('*') => path().map(|path| Self::Pattern(Pattern::new(path.as_str()))),
            _ => path().map(Self::At),
        }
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
        if let Some(host) = text.strip_prefix(SITE) {
            return Ok(Self { host: Host::Site(Site::of(&host.parse()?)), port: None });
        }
        if text == CALLS {
            return Ok(Self::CALLS);
        }
        let (host, port) = match text.rsplit_once(':') {
            Some((CALLS, _)) => return Err(Invalid), // they go to any port
            // In a range such as 2001:db8::/32, the last colon belongs to the address.
            Some((host, port)) if !port.contains('/') => (host, Some(port.parse().map_err(|_| Invalid)?)),
            _ => (text, None),
        };
        Ok(Self { host: host.parse()?, port })
    }
}

impl FromStr for Host {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let is_range = text.starts_with(|letter: char| letter.is_ascii_digit())
            && text.contains('*')
            && text.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'*'));
        if text == "*" {
            Ok(Self::Any)
        } else if is_range || text.contains('/') {
            text.parse().map(Self::Range)
        } else if !text.contains('*') {
            text.parse().map(Self::Name)
        } else if let Some(domain) = text.strip_prefix("*.").filter(|domain| !domain.contains('*')) {
            domain.parse().map(Self::Domain)
        } else {
            text.replace('*', "0").parse::<Hostname>()?; // what it stands for has to be a name
            Ok(Self::Pattern(Pattern::new(text.to_ascii_lowercase())))
        }
    }
}

impl FromStr for Range {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let Some((address, length)) = text.split_once('/') {
            let (address, length) = (address.parse().map_err(|_| Invalid)?, length.parse().map_err(|_| Invalid)?);
            return Self::new(address, length).ok_or(Invalid);
        }
        // Such as `203.0.113.*` or `203.0.*.*`. Only stars can follow a star.
        let parts: Vec<&str> = text.split('.').collect();
        let numbers: Vec<&str> = parts.iter().copied().take_while(|part| *part != "*").collect();
        let is_range = (1..4).contains(&numbers.len()) && parts.len() <= 4;
        if !is_range || parts[numbers.len()..].iter().any(|part| *part != "*") {
            return Err(Invalid);
        }
        let mut address = [0; 4];
        for (byte, number) in address.iter_mut().zip(&numbers) {
            *byte = number.parse().map_err(|_| Invalid)?;
        }
        Self::new(IpAddr::from(address), 8 * numbers.len() as u8).ok_or(Invalid)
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
            Self::Pattern(pattern) => pattern.fmt(formatter),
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
            Self::Calls => formatter.write_str(CALLS),
            Self::Site(site) => write!(formatter, "{SITE}{}", site.address()),
            Self::Domain(domain) => write!(formatter, "*.{domain}"),
            Self::Pattern(pattern) => pattern.fmt(formatter),
            Self::Range(range) => range.fmt(formatter),
            Self::Name(name) => name.fmt(formatter),
            Self::Address(address) => address.fmt(formatter),
        }
    }
}
