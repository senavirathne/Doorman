//! What the apps have done: their latest connections, and how much data they used. The menu bar app asks the
//! firewall over a local socket, and gets one item on each line.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use crate::{Action, DataUse, Host, Invalid, LimitUse, Moment, PlaceUse, Rule};

/// Where the menu bar app finds the firewall.
pub const ACTIVITY_SOCKET: &str = "/var/run/doorman.sock";

const LIMIT: usize = 200;
/// So long a connection is new, in seconds. Many apps try again after a few of them, and count as trying all the time.
const NEW_FOR: i64 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Rules that would answer the open alerts, if someone wants to allow all of that.
    pub questions: Vec<Rule>,
    /// The latest connections, newest first.
    pub recent: Vec<RecentConnection>,
    /// The apps that have used data this month or in this session.
    pub data: Vec<DataUse>,
    /// The hosts that each of them uses the most.
    pub places: Vec<PlaceUse>,
    /// When this Mac connected to its network, or to the last one. None if it wasn't on one yet.
    pub session: Option<Moment>,
    /// Of the profile in use, for all data or for single sites.
    pub limits: Vec<LimitUse>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentConnection {
    /// It would decide this connection the same way again, such as `block /usr/bin/curl example.com:443`.
    pub rule: Rule,
    /// As in `LoggedConnection`.
    pub started_by: String,
    /// Whether it was in the last seconds.
    pub is_new: bool,
}

impl RecentConnection {
    /// Whether an app keeps trying to connect, and Doorman keeps blocking it.
    pub fn is_trying(&self) -> bool {
        self.is_new && self.rule.action == Action::Block
    }
}

impl Activity {
    /// The one for all data.
    pub fn limit(&self) -> Option<&LimitUse> {
        self.limits.iter().find(|usage| usage.site == Host::Any)
    }

    /// Asks a running firewall.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Self> {
        let text = ask(socket.as_ref(), "activity")?;
        text.parse().map_err(|error: Invalid| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

/// Sends a request to a running firewall, and returns its answer.
pub(crate) fn ask(socket: &Path, request: &str) -> io::Result<String> {
    String::from_utf8(ask_for_bytes(socket, request)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn ask_for_bytes(socket: &Path, request: &str) -> io::Result<Vec<u8>> {
    let mut firewall = UnixStream::connect(socket)?;
    firewall.set_read_timeout(Some(Duration::from_secs(5)))?;
    writeln!(firewall, "{request}")?;
    // The firewall can have answered and closed its end already. macOS calls that an error, but the answer is there.
    let _ = firewall.shutdown(Shutdown::Write);
    let mut answer = Vec::new();
    firewall.read_to_end(&mut answer)?;
    Ok(answer)
}

/// Has a running firewall change something without a password. It only does that for Doorman's own app, so the
/// app proves with a second message that it is still the one that sent the first.
pub fn change(socket: impl AsRef<Path>, words: &[String]) -> Result<(), String> {
    let send = || -> io::Result<String> {
        let mut firewall = BufReader::new(UnixStream::connect(socket.as_ref())?);
        firewall.get_ref().set_read_timeout(Some(Duration::from_secs(5)))?;
        firewall.get_mut().write_all(format!("change {}\n", shell_words::join(words)).as_bytes())?;
        let mut answer = String::new();
        firewall.read_line(&mut answer)?;
        if let Some(code) = answer.strip_prefix("repeat ") {
            firewall.get_mut().write_all(code.as_bytes())?;
            answer = String::new();
            firewall.read_line(&mut answer)?;
        }
        Ok(answer.trim_end().to_string())
    };
    match send() {
        Ok(answer) if answer == "done" => Ok(()),
        Ok(problem) => Err(problem),
        Err(_) => Err("Doorman is off.".to_string()),
    }
}

/// Has a running firewall restrict an app without a password. Every program may ask, but only for apps that someone has
/// chosen for this. It can also take that back. Says why not.
pub fn restrict(socket: impl AsRef<Path>, words: &[String]) -> Result<(), String> {
    match ask(socket.as_ref(), &format!("restrict {}", shell_words::join(words))) {
        Ok(answer) if answer.trim_end() == "done" => Ok(()),
        Ok(problem) => Err(problem.trim_end().to_string()),
        Err(_) => Err("Doorman is off.".to_string()),
    }
}

impl FromStr for Activity {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut activity = Self::default();
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("asks", rule)) => activity.questions.push(rule.parse()?),
                Some(("used", data)) => activity.data.push(data.parse()?),
                Some(("at", place)) => activity.places.push(place.parse()?),
                Some(("session", start)) => activity.session = Some(start.parse()?),
                Some(("limit", limit)) => activity.limits.push(limit.parse()?),
                _ => activity.recent.push(line.parse()?),
            }
        }
        Ok(activity)
    }
}

impl fmt::Display for Activity {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.questions.iter().try_for_each(|rule| writeln!(formatter, "asks {rule}"))?;
        self.recent.iter().try_for_each(|recent| writeln!(formatter, "{recent}"))?;
        self.data.iter().try_for_each(|data| writeln!(formatter, "used {data}"))?;
        self.places.iter().try_for_each(|place| writeln!(formatter, "at {place}"))?;
        self.session.iter().try_for_each(|start| writeln!(formatter, "session {start}"))?;
        self.limits.iter().try_for_each(|limit| writeln!(formatter, "limit {limit}"))
    }
}

impl FromStr for RecentConnection {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (is_new, text) = text.strip_prefix("new ").map_or((false, text), |text| (true, text));
        let (rule, started_by) = text.split_once('\t').unwrap_or((text, ""));
        Ok(Self { rule: rule.parse()?, started_by: started_by.to_string(), is_new })
    }
}

impl fmt::Display for RecentConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}{}", if self.is_new { "new " } else { "" }, self.rule)?;
        if self.started_by.is_empty() { Ok(()) } else { write!(formatter, "\t{}", self.started_by) }
    }
}

/// One entry for each app and destination, newest first. Each has its rule, its time, and what started the app.
#[derive(Default)]
pub(crate) struct Recent(VecDeque<(Rule, Moment, String)>);

impl Recent {
    pub(crate) fn add(&mut self, rule: Rule, now: Moment, started_by: &str) {
        self.0.retain(|(old, ..)| old.app != rule.app || old.destination != rule.destination);
        self.0.push_front((rule, now, started_by.to_string()));
        self.0.truncate(LIMIT);
    }

    pub(crate) fn list(&self, now: Moment) -> Vec<RecentConnection> {
        let recent = |(rule, time, started_by): &(Rule, Moment, String)| RecentConnection {
            rule: rule.clone(),
            started_by: started_by.clone(),
            is_new: (0..=NEW_FOR).contains(&now.seconds_since(*time)),
        };
        self.0.iter().map(recent).collect()
    }
}
