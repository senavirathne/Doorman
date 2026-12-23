//! What Doorman tells people while they do something else.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::str::FromStr;

use crate::{AppPath, End, Invalid, Moment, ProfileName, Rule};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Once a day about each app.
    Blocked(BlockedApps),
    Paused(Paused),
}

/// Apps that can't connect because nobody has put them on the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedApps(pub Vec<AppPath>);

/// What is blocked for a while because it downloaded too fast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paused(pub Rule);

impl News {
    /// Has a running firewall tell its news. Returns when the firewall stops.
    pub fn watch(socket: impl AsRef<Path>, mut tell: impl FnMut(Self)) -> io::Result<()> {
        let mut firewall = UnixStream::connect(socket)?;
        writeln!(firewall, "news")?;
        for line in BufReader::new(firewall).lines() {
            if let Ok(news) = line?.parse() {
                tell(news);
            }
        }
        Ok(())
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
        match text.strip_prefix("paused ") {
            Some(paused) => paused.parse().map(Self::Paused),
            None => text.parse().map(Self::Blocked),
        }
    }
}

impl fmt::Display for News {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Blocked(apps) => apps.fmt(formatter),
            Self::Paused(paused) => write!(formatter, "paused {paused}"),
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
