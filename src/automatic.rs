//! Profiles that Doorman uses by itself, at set times and on chosen networks.

use std::fmt;
use std::io;
use std::str::FromStr;

use crate::{Invalid, Moment, Profile, ProfileName, Profiles, Router};

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const MINUTES_OF_A_DAY: u16 = 24 * 60;

/// The times at which a profile is in use, such as `mon tue 09:00-17:00`. Past midnight, it goes on into the
/// next day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// From Monday on.
    pub days: [bool; 7],
    /// Minutes since midnight.
    pub from: u16,
    pub to: u16,
}

impl Schedule {
    pub fn includes(&self, moment: Moment) -> bool {
        let minute = u16::from(moment.hour) * 60 + u16::from(moment.minute);
        let today = moment.day.weekday();
        let yesterday = (today + 6) % 7;
        if self.from < self.to {
            return self.days[today] && (self.from..self.to).contains(&minute);
        }
        (self.days[today] && minute >= self.from) || (self.days[yesterday] && minute < self.to)
    }
}

/// Switches between profiles when the time or the network changes.
pub struct Automatic {
    profiles: Profiles,
    /// The profile that belonged to the time or the network at the last check.
    last: Option<ProfileName>,
}

impl Automatic {
    pub fn new(profiles: Profiles) -> Self {
        // The time or the network can have changed while the Mac was off.
        let last = profiles.in_use_for_now().ok().flatten();
        Self { profiles, last }
    }

    /// Returns the profile that it has switched to, if any. A profile that someone picks stays until another
    /// time begins or ends, or the network changes.
    pub fn check(&mut self, now: Moment, routers: &[Router]) -> io::Result<Option<ProfileName>> {
        let is_time = |profile: &Profile| profile.schedule.as_ref().is_some_and(|schedule| schedule.includes(now));
        let is_place = |profile: &Profile| {
            // Between two networks nothing can connect, so nothing has to change.
            let stays = routers.is_empty() && self.last.as_ref() == Some(&profile.name);
            profile.networks.iter().any(|network| stays || routers.contains(&network.router))
        };
        let mut profiles = self.profiles.list()?.into_iter();
        let wanted = profiles.find(|profile| is_time(profile) || is_place(profile)).map(|profile| profile.name);
        if wanted == self.last {
            return Ok(None);
        }
        let new = match &wanted {
            Some(name) => self.profiles.switch_for_now(name)?,
            None => self.profiles.switch_back()?,
        };
        self.last = wanted;
        Ok(new)
    }
}

impl FromStr for Schedule {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (names, hours) = text.trim().rsplit_once(' ').ok_or(Invalid)?;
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
        let (from, to) = hours.split_once('-').ok_or(Invalid)?;
        Ok(Self { days, from: minutes(from)?, to: minutes(to)? })
    }
}

fn minutes(time: &str) -> Result<u16, Invalid> {
    let (hour, minute) = time.split_once(':').ok_or(Invalid)?;
    let (hour, minute) = (hour.parse::<u16>().map_err(|_| Invalid)?, minute.parse::<u16>().map_err(|_| Invalid)?);
    let is_time = hour < 24 && minute < 60 || (hour, minute) == (24, 0);
    if is_time { Ok((hour * 60 + minute) % MINUTES_OF_A_DAY) } else { Err(Invalid) }
}

impl fmt::Display for Schedule {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        for (name, _) in DAY_NAMES.iter().zip(self.days).filter(|(_, is_on)| *is_on) {
            write!(formatter, "{name} ")?;
        }
        let Self { from, to, .. } = self;
        write!(formatter, "{:02}:{:02}-{:02}:{:02}", from / 60, from % 60, to / 60, to % 60)
    }
}
