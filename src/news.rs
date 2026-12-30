//! What Doorman tells people while they do something else.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::str::FromStr;

use form_urlencoded::Serializer;

use crate::{
    AiChange, App, AppPath, Choice, End, Invalid, LimitUse, LocalStream, LogNotice, Moment, ProfileName, Profiles,
    Protection, Reason, Rule, Switch, Warning, size,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Whether a profile is in use. This comes first, and then each time that it changes.
    Switched(bool),
    /// Doorman can do less than before, or everything again.
    Protection(Protection),
    /// Once a day about each app.
    Blocked(BlockedApps),
    Paused(Paused),
    LimitEnded(LimitEnded),
    ByAi(ByAi),
    /// Something that an app has just done and that is almost certainly bad.
    Warning(Warning),
    /// Another profile is in use, or Doorman is off, because someone has scheduled that.
    Scheduled(Switch),
    /// Once for each limit of the log that someone chooses.
    Log(LogNotice),
}

/// Apps that can't connect because nobody has put them on the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedApps(pub Vec<AppPath>);

/// What is blocked for a while because it downloaded too fast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paused(pub Rule);

/// A limit whose time is over, and what was used of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitEnded(pub LimitUse);

/// What a program has just changed without an approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByAi {
    pub count: usize,
    pub first: AiChange,
}

impl News {
    /// Has a running firewall tell its news. Returns when the firewall stops.
    pub fn watch(socket: impl AsRef<Path>, mut tell: impl FnMut(Self)) -> io::Result<()> {
        let mut firewall = LocalStream::connect(socket)?;
        writeln!(firewall, "news")?;
        for line in BufReader::new(firewall).lines() {
            if let Ok(news) = line?.parse() {
                tell(news);
            }
        }
        Ok(())
    }
}

/// What a notification shows, and the page that a click on it opens. A later one about the same page takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub address: String,
    pub title: String,
    pub text: String,
}

impl News {
    /// None for what only the icon shows.
    pub fn notice(&self, profiles: &Profiles, now: Moment) -> Option<Notice> {
        let of_app = |app: &AppPath| {
            let app = Serializer::new(String::new()).append_pair("app", app.as_str()).finish();
            format!("?{app}#clicked")
        };
        let (address, title, text) = match self {
            Self::Switched(_) => return None,
            Self::Protection(protection) => ("?".to_string(), protection.title().to_string(), protection.text()),
            Self::Blocked(apps) => (of_app(apps.0.first()?), apps.title(), apps.text(&profiles.current().ok()?)),
            Self::Paused(paused) => {
                let address = if let App::At(app) = &paused.0.app { of_app(app) } else { "?".to_string() };
                (address, paused.title(), paused.text())
            }
            Self::LimitEnded(ended) => ("?".to_string(), ended.title(), ended.text()),
            Self::ByAi(changes) => ("?terminal#changes".to_string(), changes.title(), changes.text()),
            Self::Warning(warning) => (warning.address(), warning.title(), warning.text.clone()),
            Self::Scheduled(switch) => ("?schedule".to_string(), switch.title(), switch.text(now)),
            Self::Log(notice) => ("?settings#log".to_string(), notice.title(), notice.text(now)),
        };
        Some(Notice { address, title, text })
    }
}

impl Paused {
    pub fn title(&self) -> String {
        let Rule { app, destination, until, .. } = &self.0;
        let end = match until {
            Some(End::At(Moment { hour, minute, .. })) => format!(" until {hour:02}:{minute:02}"),
            _ => String::new(),
        };
        format!("{} is blocked at {destination}{end}", app.name())
    }

    pub fn text(&self) -> String {
        "It downloaded faster than its limit. Click to change that.".to_string()
    }
}

impl LimitEnded {
    pub fn title(&self) -> String {
        let LimitUse { part, limit, .. } = &self.0;
        let part = if part.is_everything() { String::new() } else { format!(" for {}", part.label()) };
        format!("The data limit of {}{part} has ended", limit.amount())
    }

    pub fn text(&self) -> String {
        let used = size(self.0.used);
        if self.0.part.is_everything() {
            format!("Apps have used {used} of it. Now there is no limit any more.")
        } else {
            format!("It has used {used} of it. Now it has no limit any more.")
        }
    }
}

impl ByAi {
    pub fn title(&self) -> String {
        format!("{} has restricted {}", self.first.program(), self.first.app_name())
    }

    pub fn text(&self) -> String {
        let others = match self.count {
            ..=1 => String::new(),
            2 => ", and there is another change".to_string(),
            count => format!(", and there are {} other changes", count - 1),
        };
        format!("{}{others}. Click to see this or take it back.", self.first.text())
    }
}

impl Switch {
    pub fn title(&self) -> String {
        let again = if self.reason == Reason::TimeIsOver { "again" } else { "now" };
        match &self.to {
            Choice::Profile(name) => format!("The profile {name} is in use {again}"),
            Choice::Off => format!("Doorman is off {again}"),
        }
    }

    pub fn text(&self, now: Moment) -> String {
        let why = match self.reason {
            Reason::Time { until: Some(until) } => {
                format!("Until {}, as someone has scheduled it.", until.brief_end(now))
            }
            Reason::Time { until: None } => "Someone has scheduled it.".to_string(),
            Reason::TimeIsOver => "The scheduled time is over.".to_string(),
            Reason::Network => "That is for this network.".to_string(),
        };
        let effect = if self.to == Choice::Off { " Every app can connect." } else { "" };
        format!("{why}{effect} Click to see the schedule.")
    }
}

impl BlockedApps {
    pub fn title(&self) -> String {
        let names: Vec<&str> = self.0.iter().map(AppPath::name).collect();
        match names[..] {
            [] => String::new(),
            [app] => format!("{app} can’t connect"),
            [first, second] => format!("{first} and {second} can’t connect"),
            [first, second, ref others @ ..] => format!("{first}, {second} and {} more can’t connect", others.len()),
        }
    }

    pub fn text(&self, profile: &ProfileName) -> String {
        match self.0[..] {
            [_] => format!("It isn’t on the list of the profile {profile}. Click to put it there."),
            _ => format!("They aren’t on the list of the profile {profile}. Click to choose from them."),
        }
    }
}

impl FromStr for News {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let "on" | "off" = text {
            Ok(Self::Switched(text == "on"))
        } else if let Some(protection) = text.strip_prefix("protection ") {
            protection.parse().map(Self::Protection)
        } else if let Some(paused) = text.strip_prefix("paused ") {
            paused.parse().map(Self::Paused)
        } else if let Some(usage) = text.strip_prefix("limit-ended ") {
            Ok(Self::LimitEnded(LimitEnded(usage.parse()?)))
        } else if let Some(change) = text.strip_prefix("by-ai ") {
            let (count, first) = change.split_once(' ').ok_or(Invalid)?;
            Ok(Self::ByAi(ByAi { count: count.parse().map_err(|_| Invalid)?, first: first.parse()? }))
        } else if let Some(warning) = text.strip_prefix("warning ") {
            warning.parse().map(Self::Warning)
        } else if let Some(switch) = text.strip_prefix("scheduled ") {
            switch.parse().map(Self::Scheduled)
        } else if let Some(notice) = text.strip_prefix("log ") {
            notice.parse().map(Self::Log)
        } else {
            text.parse().map(Self::Blocked)
        }
    }
}

impl fmt::Display for News {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Switched(is_on) => formatter.write_str(if *is_on { "on" } else { "off" }),
            Self::Protection(protection) => write!(formatter, "protection {protection}"),
            Self::Blocked(apps) => apps.fmt(formatter),
            Self::Paused(paused) => write!(formatter, "paused {paused}"),
            Self::LimitEnded(LimitEnded(usage)) => write!(formatter, "limit-ended {usage}"),
            Self::ByAi(ByAi { count, first }) => write!(formatter, "by-ai {count} {first}"),
            Self::Warning(warning) => write!(formatter, "warning {warning}"),
            Self::Scheduled(switch) => write!(formatter, "scheduled {switch}"),
            Self::Log(notice) => write!(formatter, "log {notice}"),
        }
    }
}

impl FromStr for Paused {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let rule: Rule = format!("block {text}").parse()?;
        if rule.until.is_some() { Ok(Self(rule)) } else { Err(Invalid) }
    }
}

impl fmt::Display for Paused {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0.words()[1..].join(" "))
    }
}

impl FromStr for BlockedApps {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        text.split('\t').map(str::parse).collect::<Result<_, _>>().map(Self)
    }
}

impl fmt::Display for BlockedApps {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let apps: Vec<&str> = self.0.iter().map(AppPath::as_str).collect();
        formatter.write_str(&apps.join("\t"))
    }
}
