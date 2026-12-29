//! A report of a problem. People send it themselves, as an issue on GitHub or as a mail, so nothing leaves the Mac
//! without them.

use std::collections::VecDeque;
use std::fmt::{self, Display};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::str::FromStr;
use std::sync::LazyLock;

use form_urlencoded::Serializer;
use regex_lite::{Captures, Regex};

use crate::activity::ask;
use crate::calendar::duration;
use crate::words::PC;
use crate::{About, Action, AppPath, ISSUES, Invalid, LoggedConnection, Router, VERSION, size};

/// The mail address for reports is in this file. So it can change without an update, and the app doesn't have it.
pub const REPORT_ADDRESS: &str = "https://raw.githubusercontent.com/senavirathne/Doorman/main/report-address.txt";
/// Asks the firewall for that address.
pub(crate) const READ_REPORT_ADDRESS: &str = "report-address";
/// So many connections of an app are in a report.
const MOST_CONNECTIONS: usize = 20;
/// GitHub has people sign in first, and passes the link on as a part of another one. Tries have shown that it gets lost
/// if that is longer than about 7,600 characters.
const LONGEST_LINK: usize = 7_500;
const LONGEST_TITLE: usize = 80;

pub struct ProblemReport {
    title: String,
    text: String,
}

/// What a report has besides the words of the person.
pub struct Facts {
    pub about: About,
    pub state: State,
    /// What went wrong in the firewall.
    pub problems: io::Result<Vec<String>>,
    /// The latest ones of an app, if someone wants them in the report.
    pub connections: Option<(AppPath, io::Result<Vec<LoggedConnection>>)>,
    /// These stay out of the report.
    pub own_addresses: Vec<IpAddr>,
    /// So do these names.
    pub networks: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    /// Someone has chosen that.
    Off,
    NotRunning,
}

/// How someone sends a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    GitHub,
    Mail,
}

/// Leads to a report that someone only has to send.
pub struct Link {
    pub address: String,
    /// Whether the report is in it. It isn't if it is too long.
    pub has_text: bool,
}

/// One address, and nothing that could send the mail somewhere else too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAddress(String);

impl ProblemReport {
    pub fn new(what: &str, facts: &Facts) -> Self {
        let what = facts.clean(what.trim(), |address| facts.own_addresses.contains(&address)).replace("\r\n", "\n");
        Self { title: title(&what), text: format!("{what}\n\n{}", facts.text()) }
    }

    /// GitHub's page for a new issue.
    pub fn issue(&self) -> Link {
        link(&format!("{ISSUES}/new"), ("title", &self.title), ("body", &self.text))
    }

    /// A draft in the mail app.
    pub fn mail(&self, to: &MailAddress) -> Link {
        let subject = format!("Doorman: {}", self.title);
        link(&format!("mailto:{to}"), ("subject", &subject), ("body", &self.text.replace('\n', "\r\n")))
    }
}

impl Facts {
    /// An error if they are about an app that nobody knows, as after a mistake in its path.
    pub fn check(&self) -> Result<(), String> {
        match &self.connections {
            Some((app, Ok(connections))) if connections.is_empty() && app.is_missing() => {
                Err(format!("There is no app at {app}, and it has had no connections lately. Check the path."))
            }
            _ => Ok(()),
        }
    }

    /// On GitHub, the indented lines are blocks of code. So nothing in them means anything there.
    fn text(&self) -> String {
        let state = match self.state {
            State::On => "is on",
            State::Off => "is off",
            State::NotRunning => "isn’t running",
        };
        let first = [format!("Doorman {VERSION} {state}"), self.about.system.clone()];
        let times = self.about.times().map(|(name, time)| format!("{name}: {time}"));
        let mut text = indented(first.into_iter().chain(times));
        // They can have an address that the Mac had earlier.
        let problems = self.problems.as_ref().map(|all| all.iter().map(|one| self.clean(one, |_| true)).collect());
        text += &section("Latest errors of the firewall", problems);
        if let Some((app, connections)) = &self.connections {
            let is_own = |address| self.own_addresses.contains(&address);
            let lines = connections.as_ref().map(|all| all.iter().map(|one| self.clean(&line(one), is_own)).collect());
            text += &section(&format!("Latest connections of {}", app.name()), lines);
        }
        text
    }

    /// Leaves out who uses the Mac, and where it is.
    fn clean(&self, text: &str, is_private: impl Fn(IpAddr) -> bool) -> String {
        static HOME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/Users/[^/\s:;,"“”‘’()\[\]]+"#).unwrap());
        // On Windows, the name of a person can have spaces. So it goes on until the next backslash, if there is one.
        static HOME_ON_WINDOWS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)[a-z]:[\\/]users[\\/]([^\\/:;\n]+\\|[^\\/\s:;,"“”‘’()\[\]]+)"#).unwrap()
        });
        static LOGIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"://[^/\s@]+@").unwrap());
        static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[[:alnum:]:.%]+").unwrap());
        let home = |found: &Captures| if &found[0] == "/Users/Shared" { found[0].to_string() } else { "~".to_string() };
        let home_on_windows = |found: &Captures| {
            let name = found[1].trim_end_matches('\\');
            let backslash = &found[1][name.len()..];
            if name.eq_ignore_ascii_case("Public") { found[0].to_string() } else { format!("~{backslash}") }
        };
        let numbers = |found: &Captures| {
            let text = found[0].trim_end_matches(['.', ':']);
            let (mark, port) = match (text.parse::<SocketAddr>(), text.split('%').next().and_then(|ip| ip.parse().ok()))
            {
                (Ok(address), _) => (Some(address.ip()), format!(":{}", address.port())),
                (_, address) => (address, String::new()),
            };
            let new = match mark {
                Some(address) if self.own_addresses.contains(&address) => format!("[this {PC}]{port}"),
                Some(address) if is_private(address) => format!("[address]{port}"),
                None if text.parse::<Router>().is_ok() => "[router]".to_string(),
                _ => text.to_string(),
            };
            new + &found[0][text.len()..]
        };
        let text = HOME_ON_WINDOWS.replace_all(text, home_on_windows);
        let text = HOME.replace_all(&text, home);
        let text = LOGIN.replace_all(&text, "://[name and password]@");
        let text = NUMBERS.replace_all(&text, numbers).into_owned();
        self.networks.iter().fold(text, |text, name| replace_name(&text, name, "[network]"))
    }
}

/// Those of an app and its helpers that a report has room for, from the oldest on.
pub fn latest_connections(app: &AppPath, log: impl Iterator<Item = LoggedConnection>) -> Vec<LoggedConnection> {
    let mut latest = VecDeque::new();
    for connection in log.filter(|connection| app.contains(&connection.program)) {
        latest.push_back(connection);
        if latest.len() > MOST_CONNECTIONS {
            latest.pop_front();
        }
    }
    latest.into()
}

fn section(title: &str, lines: Result<Vec<String>, &io::Error>) -> String {
    match lines {
        Ok(lines) if lines.is_empty() => format!("\n{title}: none\n"),
        Ok(lines) => format!("\n{title}:\n\n{}", indented(lines)),
        Err(error) => format!("\n{title}: can’t be read, {error}\n"),
    }
}

fn indented(lines: impl IntoIterator<Item = String>) -> String {
    lines.into_iter().map(|line| format!("    {line}\n")).collect()
}

/// Such as `2026-12-25 20:31:05 allow example.com:443 (93.184.216.34), 2 s, 1 KB sent, 34 KB received`.
fn line(connection: &LoggedConnection) -> String {
    let LoggedConnection { start, action, host, address, is_call, .. } = connection;
    let place = match host {
        Some(host) => format!("{host}:{} ({})", address.port(), address.ip()),
        None => address.to_string(),
    };
    let call = if *is_call { ", a call" } else { "" };
    let proxy = if connection.proxy.is_some() { ", through a proxy" } else { "" };
    let rest = match (action, &connection.list) {
        (Action::Allow, _) => {
            let [sent, received] = [connection.sent, connection.received].map(size);
            format!(", {}, {sent} sent, {received} received", duration(connection.seconds))
        }
        (Action::Block, Some(list)) => format!(", by the list {list}"),
        (Action::Block, None) => String::new(),
    };
    format!("{start} {action} {place}{call}{proxy}{rest}")
}

/// Its first line, or as many whole words of it as fit.
fn title(what: &str) -> String {
    let line = what.lines().next().unwrap_or_default().trim();
    let mut title = String::new();
    for word in line.split_whitespace() {
        if title.chars().count() + word.chars().count() >= LONGEST_TITLE && !title.is_empty() {
            return title + "…";
        }
        title += if title.is_empty() { "" } else { " " };
        title += word;
    }
    title
}

/// A name can be the beginning of another word.
fn replace_name(text: &str, name: &str, by: &str) -> String {
    let (mut new, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once(name).filter(|_| !name.is_empty()) {
        let is_whole = !before.ends_with(char::is_alphanumeric) && !after.starts_with(char::is_alphanumeric);
        new += before;
        new += if is_whole { by } else { name };
        rest = after;
    }
    new + rest
}

fn link(page: &str, title: (&str, &str), text: (&str, &str)) -> Link {
    // A mail app would show a plus sign for each space.
    let encode =
        |pairs: &[(&str, &str)]| Serializer::new(String::new()).extend_pairs(pairs).finish().replace('+', "%20");
    let address = format!("{page}?{}", encode(&[title, text]));
    if encode(&[("", &address)]).len() <= LONGEST_LINK {
        Link { address, has_text: true }
    } else {
        Link { address: format!("{page}?{}", encode(&[title])), has_text: false }
    }
}

impl Display for ProblemReport {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl MailAddress {
    /// Has the firewall read the file, because its own connections pass whatever the rules say.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Self> {
        let answer = ask(socket.as_ref(), READ_REPORT_ADDRESS)?;
        answer.parse().map_err(|_| io::Error::other("there is no answer"))
    }
}

impl FromStr for Way {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "github" => Ok(Self::GitHub),
            "mail" => Ok(Self::Mail),
            _ => Err(Invalid),
        }
    }
}

/// Spaces and the end of a line around it don't matter.
impl FromStr for MailAddress {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^[A-Za-z0-9_+-]+(\.[A-Za-z0-9_+-]+)*@([A-Za-z0-9-]+\.)+[A-Za-z]{2,}$").unwrap()
        });
        let text = text.trim();
        if text.len() <= 254 && ADDRESS.is_match(text) { Ok(Self(text.to_string())) } else { Err(Invalid) }
    }
}

impl Display for MailAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
