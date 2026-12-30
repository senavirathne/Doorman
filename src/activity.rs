//! What the apps have done: their latest connections, and how much data they used. The menu bar app asks the
//! firewall over a local socket, and gets one item on each line.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use crate::words::PC;
use crate::{Action, DataUse, Invalid, LimitUse, LocalStream, Moment, PlaceUse, Protection, Rule};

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
    /// Of the profile in use, for all data or for single apps and sites.
    pub limits: Vec<LimitUse>,
    /// Why some connections fail, such as `the proxy work: nothing answers at 127.0.0.1:1080`.
    pub problems: Vec<String>,
    pub protection: Protection,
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
        self.limits.iter().find(|usage| usage.part.is_everything())
    }

    /// Asks a running firewall.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Self> {
        let text = ask(socket.as_ref(), "activity")?;
        let problem = |_| format!("the firewall seems to have another version, so restart this {PC}");
        text.parse().map_err(|error| io::Error::new(io::ErrorKind::InvalidData, problem(error)))
    }

    /// Has a running firewall count the data of the session from zero.
    pub fn begin_session(socket: impl AsRef<Path>) -> io::Result<()> {
        ask(socket.as_ref(), "new-session").map(drop)
    }
}

/// Sends a request to a running firewall, and returns its answer.
pub(crate) fn ask(socket: &Path, request: &str) -> io::Result<String> {
    String::from_utf8(ask_for_bytes(socket, request)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn ask_for_bytes(socket: &Path, request: &str) -> io::Result<Vec<u8>> {
    ask_within(Duration::from_secs(5), socket, request)
}

pub(crate) fn ask_within(time: Duration, socket: &Path, request: &str) -> io::Result<Vec<u8>> {
    let mut answer = Vec::new();
    stream(time, socket, request)?.read_to_end(&mut answer)?;
    Ok(answer)
}

/// For an answer that is too long to have all of it at once.
pub(crate) fn ask_for_stream(socket: &Path, request: &str) -> io::Result<LocalStream> {
    stream(Duration::from_secs(5), socket, request)
}

fn stream(time: Duration, socket: &Path, request: &str) -> io::Result<LocalStream> {
    let mut firewall = LocalStream::connect(socket)?;
    firewall.set_read_timeout(Some(time))?;
    writeln!(firewall, "{request}")?;
    Ok(firewall)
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
                Some(("problem", problem)) => activity.problems.push(problem.to_string()),
                Some(("protection", protection)) => activity.protection = protection.parse()?,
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
        self.limits.iter().try_for_each(|limit| writeln!(formatter, "limit {limit}"))?;
        self.problems.iter().try_for_each(|problem| writeln!(formatter, "problem {problem}"))?;
        if self.protection == Protection::Everything {
            return Ok(());
        }
        writeln!(formatter, "protection {}", self.protection)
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
