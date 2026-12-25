//! Blocks a site for a while once an app downloads from it too fast, such as a large file.

use std::fmt;
use std::str::FromStr;

use crate::calendar::minutes_of;
use crate::download_speed::LastSeconds;
use crate::rule::specificity;
use crate::{Action, App, AveragedOver, Connection, Destination, End, Host, Invalid, Moment, Rule, Rules, Speed};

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
    /// The rule that blocks what the connection belongs to, for at least so long. It has to come before the one that
    /// allows it, so it takes the place of one that is more exact.
    fn rule(&self, connection: &Connection, allowed_by: Option<&Rule>, now: Moment) -> Rule {
        let app = if self.app == App::Any { App::At(connection.app.bundle()) } else { self.app.clone() };
        let mut destination = self.destination.clone();
        if destination.host == Host::Any {
            destination.host = Destination::of(connection).host;
        }
        let end = now.in_minutes(self.time.0 + u32::from(now.second > 0));
        let until = Some(End::At(Moment { second: 0, ..end }));
        let block = Rule { action: Action::Block, app, destination, until };
        match allowed_by.filter(|rule| rule.specificity() > block.specificity()) {
            Some(Rule { app, destination, .. }) => {
                let exactness = |app: &App| specificity(app, &Destination::EVERYTHING);
                // Other apps have nothing to do with it.
                let app = if exactness(app) > exactness(&block.app) { app.clone() } else { block.app };
                Rule { app, destination: destination.clone(), ..block }
            }
            None => block,
        }
    }

    pub(crate) fn includes(&self, connection: &Connection) -> bool {
        self.app.includes(&connection.app) && self.destination.includes(connection)
    }

    /// Whether this rule lets a connection through anyway, because it allows the site for a while.
    fn has_exception(&self, rule: &Rule) -> bool {
        let exactness = |destination: &Destination| specificity(&App::Any, destination);
        let names_site = rule.destination.host != Host::Any;
        rule.until.is_some() && names_site && exactness(&rule.destination) >= exactness(&self.destination)
    }
}

/// The rules that have to block for a while what is too fast now, each with the pause that wants it. The local network
/// may always be fast.
pub(crate) fn too_fast<'a>(
    rules: &Rules,
    downloads: impl Iterator<Item = (&'a Connection, &'a LastSeconds)> + Clone,
    now: Moment,
) -> Vec<(Rule, Pause)> {
    let mut blocks = Vec::new();
    for pause in rules.pauses() {
        let mut speeds = Vec::<(Rule, u64)>::new();
        for (connection, last_seconds) in downloads.clone() {
            let rule = rules.deciding_rule(connection);
            let is_settled = |rule: &Rule| rule.action == Action::Block || pause.has_exception(rule);
            if connection.is_local() || !pause.includes(connection) || rule.is_some_and(is_settled) {
                continue;
            }
            let (block, bits) = (pause.rule(connection, rule, now), last_seconds.average(pause.over) * 8);
            match speeds.iter_mut().find(|(rule, _)| *rule == block) {
                Some((_, sum)) => *sum += bits,
                None => speeds.push((block, bits)),
            }
        }
        let is_too_fast = |(_, bits): &(Rule, u64)| *bits > pause.speed.bits_per_second();
        blocks.extend(speeds.into_iter().filter(is_too_fast).map(|(rule, _)| (rule, pause.clone())));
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
            destination: destination.parse::<Destination>()?.but_calls()?,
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
        minutes_of(text).filter(|minutes| *minutes <= Self::LONGEST).map(Self).ok_or(Invalid)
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
