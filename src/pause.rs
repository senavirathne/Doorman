//! Blocks a site for a while once an app downloads from it too fast, such as a large file.

use std::fmt;
use std::str::FromStr;

use crate::rule::specificity;
use crate::{
    Action, App, AveragedOver, Connection, Destination, DownloadSpeed, End, Host, Invalid, Moment, Rule, Rules, Speed,
};

/// Such as `/Applications/Chat.app * above 5 Mbit/s over 10 s for 30 min`. A star stands for whichever app or site
/// is too fast, and only that one gets blocked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pause {
    pub app: App,
    pub destination: Destination,
    /// The highest average that is still fine.
    pub speed: Speed,
    pub over: AveragedOver,
    pub time: PauseTime,
}

/// Such as `30 min` or `2 h`, up to a week.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PauseTime(u32);

impl PauseTime {
    const LONGEST: u32 = 7 * 24 * 60;

    pub fn minutes(self) -> u32 {
        self.0
    }
}

impl Pause {
    /// The rule that blocks what the connection belongs to, for at least so long.
    fn rule(&self, connection: &Connection, now: Moment) -> Rule {
        let app = if self.app == App::Any { App::At(connection.app.bundle()) } else { self.app.clone() };
        let mut destination = self.destination.clone();
        if destination.host == Host::Any {
            destination.host = Destination::of(connection).host;
        }
        let end = now.in_minutes(self.time.0 + u32::from(now.second > 0));
        Rule { action: Action::Block, app, destination, until: Some(End::At(Moment { second: 0, ..end })) }
    }

    /// Whether it is about a connection that this rule allows. The rule comes first if it names the site more exactly,
    /// or allows the same one for a while.
    fn covers(&self, connection: &Connection, rule: Option<&Rule>) -> bool {
        let exactness = |destination: &Destination| specificity(&App::Any, destination);
        let comes_first = |rule: &Rule| {
            let is_exception =
                rule.until.is_some() && rule.destination == self.destination && self.destination.host != Host::Any;
            rule.action == Action::Block || is_exception || exactness(&rule.destination) > exactness(&self.destination)
        };
        self.app.includes(&connection.app) && self.destination.includes(connection) && !rule.is_some_and(comes_first)
    }
}

/// The rules that have to block for a while what is too fast now. The local network may always be fast.
pub(crate) fn too_fast(rules: &Rules, downloads: &[(Connection, DownloadSpeed)], now: Moment) -> Vec<Rule> {
    let mut blocks = Vec::new();
    for pause in rules.pauses() {
        let mut speeds = Vec::<(Rule, u64)>::new();
        for (connection, speed) in downloads {
            if connection.is_local() || !pause.covers(connection, rules.deciding_rule(connection)) {
                continue;
            }
            let (block, bits) = (pause.rule(connection, now), speed.over(pause.over) * 8);
            match speeds.iter_mut().find(|(rule, _)| *rule == block) {
                Some((_, sum)) => *sum += bits,
                None => speeds.push((block, bits)),
            }
        }
        let is_too_fast = |(_, bits): &(Rule, u64)| *bits > pause.speed.bits_per_second();
        blocks.extend(speeds.into_iter().filter(is_too_fast).map(|(rule, _)| rule));
    }
    blocks
}

impl FromStr for Pause {
    type Err = Invalid;

    /// An app's path may hold spaces.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (place, rest) = text.trim().rsplit_once(" above ").ok_or(Invalid)?;
        let (app, destination) = place.rsplit_once(char::is_whitespace).ok_or(Invalid)?;
        let (speed, time) = rest.split_once(" for ").ok_or(Invalid)?;
        let (speed, over) = speed.split_once(" over ").ok_or(Invalid)?;
        Ok(Self {
            app: app.trim().parse()?,
            destination: destination.parse()?,
            speed: speed.parse()?,
            over: over.strip_suffix(" s").ok_or(Invalid)?.parse()?,
            time: time.parse()?,
        })
    }
}

impl fmt::Display for Pause {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { app, destination, speed, over, time } = self;
        write!(formatter, "{app} {destination} above {speed} over {over} s for {time}")
    }
}

impl FromStr for PauseTime {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (number, unit) = text.split_once(' ').ok_or(Invalid)?;
        let number: u32 = number.parse().map_err(|_| Invalid)?;
        let minutes = match unit {
            "min" => Some(number),
            "h" => number.checked_mul(60),
            _ => None,
        };
        minutes.filter(|minutes| (1..=Self::LONGEST).contains(minutes)).map(Self).ok_or(Invalid)
    }
}

impl fmt::Display for PauseTime {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        if self.0.is_multiple_of(60) {
            write!(formatter, "{} h", self.0 / 60)
        } else {
            write!(formatter, "{} min", self.0)
        }
    }
}
