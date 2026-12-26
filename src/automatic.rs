//! Profiles that Doorman uses by itself, at set times and on chosen networks. It can also be off at set times.

use std::fmt;
use std::io;
use std::str::FromStr;

use crate::question::list_of;
use crate::{Choice, Day, End, Invalid, Moment, Profile, Profiles, Router};

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const MINUTES_OF_A_DAY: u16 = 24 * 60;

/// When Doorman uses a profile by itself, or is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Schedule {
    /// Such as `mon tue 09:00-17:00`. Past midnight, it goes on into the next day.
    EachWeek {
        /// From Monday on.
        days: [bool; 7],
        /// Minutes since midnight.
        from: u16,
        to: u16,
    },
    /// Such as `2026-12-24 18:00 to 2026-12-27 08:00`.
    Once { from: Moment, to: Moment },
}

impl Schedule {
    pub fn includes(&self, moment: Moment) -> bool {
        self.time_around(moment).is_some()
    }

    /// Whether it never comes again.
    pub fn has_ended(&self, now: Moment) -> bool {
        matches!(self, Self::Once { to, .. } if *to <= now)
    }

    /// When the time that includes this moment began, and when it ends.
    fn time_around(&self, moment: Moment) -> Option<(Moment, Moment)> {
        let includes = |(from, to): &(Moment, Moment)| (*from..*to).contains(&moment);
        self.times_from(moment.day.previous()).find(includes)
    }

    /// When it begins or ends the next time.
    fn next_change(&self, moment: Moment) -> Option<Moment> {
        let changes = self.times_from(moment.day.previous()).flat_map(|(from, to)| [from, to]);
        changes.filter(|change| *change > moment).min()
    }

    /// Its times that begin on this day or in the week after it. A date has only one, whenever that is.
    fn times_from(&self, day: Day) -> impl Iterator<Item = (Moment, Moment)> {
        let (once, each_week) = match self {
            Self::Once { from, to } => (Some((*from, *to)), None),
            Self::EachWeek { days, from, to } => (None, Some((*days, *from, *to))),
        };
        let week = std::iter::successors(Some(day), |day| Some(day.next())).take(9);
        let times = each_week.into_iter().flat_map(move |(days, from, to)| {
            let is_wanted = move |day: &Day| days[day.weekday()];
            let time = move |day: Day| (at(day, from), at(if from < to { day } else { day.next() }, to));
            week.clone().filter(is_wanted).map(time)
        });
        once.into_iter().chain(times)
    }

    /// For people, who know what day it is, such as `Monday to Friday, 09:00 to 17:00`.
    pub fn label(&self, now: Moment) -> String {
        match self {
            Self::EachWeek { days, from, to } => {
                let hours = if from == to {
                    "all day".to_string()
                } else {
                    format!("{} to {}", clock(*from), clock(end_of_hours(*to)))
                };
                format!("{}, {hours}", days_label(days))
            }
            Self::Once { from, to } => {
                let (day, time) = to.as_end();
                let day = if day == from.day { String::new() } else { format!("{} ", day.brief(now.day)) };
                format!("{} to {day}{time}", from.with_date(now))
            }
        }
    }

    /// To come behind what happens then, such as `on weekdays from 09:00 to 17:00`.
    pub(crate) fn when(&self, now: Moment) -> String {
        let Self::EachWeek { days, from, to } = self else { return format!("from {}", self.label(now)) };
        let days = match days {
            [true, true, true, true, true, false, false] => "on weekdays".to_string(),
            [false, false, false, false, false, true, true] => "at weekends".to_string(),
            days if days.iter().all(|day| *day) => "every day".to_string(),
            days => format!("on {}", list_of(&chosen(days).map(|day| NAMES[day].to_string()).collect::<Vec<_>>())),
        };
        let hours = format!(" from {} to {}", clock(*from), clock(end_of_hours(*to)));
        days + if from == to { ", all day" } else { &hours }
    }

    /// As in a file. Versions up to 0.7.5 can't read 24:00 behind a date.
    pub(crate) fn line(&self) -> String {
        match self {
            Self::EachWeek { .. } => self.to_string(),
            Self::Once { from, to } => format!("{} to {}", End::At(*from), End::At(*to)),
        }
    }
}

/// Whether hours such as `10:00-10:00` begin and end at the same time. `00:00-24:00` is a whole day.
pub(crate) fn are_ambiguous(hours: &str) -> bool {
    let times = hours.split_once('-').map(|(from, to)| (minutes(from), minutes(to)));
    matches!(times, Some((Ok(from), Ok(to))) if from != 0 && from % MINUTES_OF_A_DAY == to % MINUTES_OF_A_DAY)
}

fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Midnight at the end is 24:00.
fn end_of_hours(to: u16) -> u16 {
    if to == 0 { MINUTES_OF_A_DAY } else { to }
}

fn at(day: Day, minutes: u16) -> Moment {
    Moment { day, hour: (minutes / 60) as u8, minute: (minutes % 60) as u8, second: 0 }
}

const NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

fn chosen(days: &[bool; 7]) -> impl Iterator<Item = usize> {
    (0..7).filter(|day| days[*day])
}

/// Such as `Monday to Friday`, or `Monday, Wednesday and Friday`.
fn days_label(days: &[bool; 7]) -> String {
    let chosen: Vec<usize> = chosen(days).collect();
    match chosen[..] {
        [0, .., 6] if chosen.len() == 7 => "Every day".to_string(),
        [first, _, .., last] if last - first + 1 == chosen.len() && chosen.len() > 2 => {
            format!("{} to {}", NAMES[first], NAMES[last])
        }
        _ => list_of(&chosen.iter().map(|day| NAMES[*day].to_string()).collect::<Vec<_>>()),
    }
}

/// What all times come to.
pub struct Timetable(Vec<(Choice, Schedule)>);

impl Timetable {
    pub fn new(profiles: &[Profile], off: &[Schedule]) -> Self {
        let of_profile = |profile: &Profile| {
            let choice = Choice::Profile(profile.name.clone());
            profile.schedules.iter().map(move |schedule| (choice.clone(), schedule.clone())).collect::<Vec<_>>()
        };
        let off = off.iter().map(|schedule| (Choice::Off, schedule.clone()));
        Self(profiles.iter().flat_map(of_profile).chain(off).collect())
    }

    /// Those of each profile, and then those at which Doorman is off.
    pub fn times(&self) -> impl Iterator<Item = &(Choice, Schedule)> {
        self.0.iter()
    }

    /// The choice whose time it is. A date comes before the days of the week. Between two of the same kind, the one that
    /// began later wins, as a break does at work.
    pub fn at(&self, moment: Moment) -> Option<&Choice> {
        let rank = |schedule: &Schedule| {
            let (began, _) = schedule.time_around(moment)?;
            Some((matches!(schedule, Schedule::Once { .. }), began))
        };
        let ranked = self.0.iter().filter_map(|(choice, schedule)| Some((rank(schedule)?, choice)));
        // The first of equals
        ranked.rev().max_by_key(|(rank, _)| *rank).map(|(_, choice)| choice)
    }

    /// When the time of another choice begins, or none's. None if that never happens.
    pub fn next_change(&self, moment: Moment) -> Option<Moment> {
        let now = self.at(moment);
        let next = |moment: &Moment| self.0.iter().filter_map(|(_, schedule)| schedule.next_change(*moment)).min();
        // Every day can begin a new time of the same choice. A week later, it all begins again, except for dates.
        let most = 14 * self.0.len() + 14;
        std::iter::successors(next(&moment), next).take(most).find(|change| self.at(*change) != now)
    }
}

/// What Doorman does by itself, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub to: Choice,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It is time for this profile. None if that never ends.
    Time { until: Option<Moment> },
    /// That is over, so another one is back.
    TimeIsOver,
    /// The Mac has come to a network, or has left one.
    Network,
}

/// Switches between profiles, and Doorman off and on, when the time or the network changes.
pub struct Automatic {
    profiles: Profiles,
}

impl Automatic {
    pub fn new(profiles: Profiles) -> Self {
        Self { profiles }
    }

    /// Returns what it has done, if anything. What someone chooses stays until another time begins or ends, or the network
    /// changes.
    pub fn check(&self, now: Moment, routers: &[Router]) -> io::Result<Option<Switch>> {
        self.forget_past_dates(now)?;
        // What they asked for at the last check. That can be long ago, and someone can have loaded another state since.
        let last_plan = self.profiles.last_plan()?;
        let profiles = self.profiles.list()?;
        let timetable = Timetable::new(&profiles, &self.profiles.off_times()?);
        let last = last_plan.as_ref().map(|last| &last.to);
        let time = timetable.at(now).map(|choice| {
            let until = timetable.next_change(now);
            Switch { to: choice.clone(), reason: Reason::Time { until } }
        });
        let place = profiles.iter().find_map(|profile| {
            let choice = Choice::Profile(profile.name.clone());
            // Between two networks nothing can connect, so nothing has to change.
            let stays = routers.is_empty() && last == Some(&choice);
            let is_there = profile.networks.iter().any(|network| stays || routers.contains(&network.router));
            is_there.then_some(Switch { to: choice, reason: Reason::Network })
        });
        let plan = time.or(place);
        if plan.as_ref().map(|plan| &plan.to) == last {
            return Ok(None);
        }
        let reason = match (&plan, &last_plan) {
            (Some(Switch { reason: reason @ Reason::Time { .. }, .. }), _) => reason.clone(),
            (_, Some(Switch { reason: Reason::Time { .. }, .. })) => Reason::TimeIsOver,
            _ => Reason::Network,
        };
        let new = match &plan {
            Some(plan) => self.profiles.switch_for_now(&plan.to)?,
            None => self.profiles.switch_back()?,
        };
        self.profiles.remember(plan.as_ref())?;
        Ok(new.map(|to| Switch { to, reason }))
    }

    fn forget_past_dates(&self, now: Moment) -> io::Result<()> {
        let profiles = self.profiles.list()?.into_iter().map(|profile| Choice::Profile(profile.name));
        for choice in profiles.chain([Choice::Off]) {
            let times = self.profiles.times_of(&choice)?;
            if times.load()?.schedules().any(|schedule| schedule.has_ended(now)) {
                times.change(|times| times.remove_schedules(|schedule| schedule.has_ended(now)))?;
            }
        }
        Ok(())
    }
}

/// Such as `until 2026-12-21 17:00:00 Work`.
impl fmt::Display for Switch {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self.reason {
            Reason::Time { until: Some(until) } => write!(formatter, "until {until} ")?,
            Reason::Time { until: None } => formatter.write_str("always ")?,
            Reason::TimeIsOver => formatter.write_str("again ")?,
            Reason::Network => formatter.write_str("network ")?,
        }
        self.to.fmt(formatter)
    }
}

impl FromStr for Switch {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (reason, rest) = text.split_once(' ').ok_or(Invalid)?;
        let (reason, choice) = match reason {
            "until" => {
                let at = rest.match_indices(' ').nth(1).ok_or(Invalid)?.0;
                (Reason::Time { until: Some(rest[..at].parse()?) }, &rest[at + 1..])
            }
            "always" => (Reason::Time { until: None }, rest),
            "again" => (Reason::TimeIsOver, rest),
            "network" => (Reason::Network, rest),
            _ => return Err(Invalid),
        };
        Ok(Self { to: choice.parse()?, reason })
    }
}

impl FromStr for Schedule {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let Some((from, to)) = text.split_once(" to ") {
            let to = match to.trim().strip_suffix(" 24:00") {
                Some(day) => at(day.parse::<Day>()?.next(), 0),
                None => to.trim().parse()?,
            };
            let from = from.trim().parse()?;
            return if from < to { Ok(Self::Once { from, to }) } else { Err(Invalid) };
        }
        let (names, hours) = text.trim().rsplit_once(' ').ok_or(Invalid)?;
        let (from, to) = hours.split_once('-').ok_or(Invalid)?;
        let (from, to) = (minutes(from)? % MINUTES_OF_A_DAY, minutes(to)? % MINUTES_OF_A_DAY);
        if let Ok(day) = names.parse::<Day>() {
            let last = if from < to { day } else { day.next() };
            return Ok(Self::Once { from: at(day, from), to: at(last, to) });
        }
        let day = |name: &str| DAY_NAMES.iter().position(|day| *day == name).ok_or(Invalid);
        let mut days = [false; 7];
        for name in names.split_whitespace() {
            let range = match name.split_once('-') {
                _ if name == "daily" => 0..=6,
                Some((first, last)) => day(first)?..=day(last)?,
                None => day(name)?..=day(name)?,
            };
            if range.is_empty() {
                return Err(Invalid);
            }
            days[range].fill(true);
        }
        Ok(Self::EachWeek { days, from, to })
    }
}

/// Since midnight, up to 24:00.
fn minutes(time: &str) -> Result<u16, Invalid> {
    let (hour, minute) = time.split_once(':').ok_or(Invalid)?;
    let (hour, minute) = (hour.parse::<u16>().map_err(|_| Invalid)?, minute.parse::<u16>().map_err(|_| Invalid)?);
    let is_time = hour < 24 && minute < 60 || (hour, minute) == (24, 0);
    if is_time { Ok(hour * 60 + minute) } else { Err(Invalid) }
}

impl fmt::Display for Schedule {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::EachWeek { days, from, to } => {
                for (name, _) in DAY_NAMES.iter().zip(days).filter(|(_, is_on)| **is_on) {
                    write!(formatter, "{name} ")?;
                }
                write!(formatter, "{}-{}", clock(*from), clock(end_of_hours(*to)))
            }
            Self::Once { from, to } => {
                let (day, time) = to.as_end();
                write!(formatter, "{} to {day} {time}", End::At(*from))
            }
        }
    }
}
