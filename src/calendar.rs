use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use crate::Invalid;

/// A day on this Mac's calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// A time on this Mac's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment {
    pub day: Day,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The days of the log that someone wants to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Days {
    /// The last ones, today included.
    Last(u32),
    /// From one day to a later one, or a single day. Both are included.
    Between(Day, Day),
}

impl Days {
    /// In either order.
    pub fn between(one: Day, other: Day) -> Self {
        Self::Between(one.min(other), one.max(other))
    }

    /// The first one and the last one.
    pub fn range(self, today: Day) -> RangeInclusive<Day> {
        const EARLIEST: Day = Day { year: 0, month: 1, day: 1 };
        match self {
            Self::Last(number) => today.in_days(1 - i64::from(number)).unwrap_or(EARLIEST)..=today,
            Self::Between(first, last) => first..=last,
        }
    }

    /// Whether a time needs its day to be clear.
    pub(crate) fn are_several(self) -> bool {
        !matches!(self, Self::Last(..=1)) && !matches!(self, Self::Between(first, last) if first == last)
    }
}

impl Moment {
    /// The local time.
    pub fn now() -> Self {
        // SAFETY: the time and the result outlive both calls, and all zeros are a valid `tm`.
        let now = unsafe {
            let mut now: libc::tm = std::mem::zeroed();
            libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut now);
            now
        };
        let day = Day { year: (now.tm_year + 1900) as u16, month: (now.tm_mon + 1) as u8, day: now.tm_mday as u8 };
        Self { day, hour: now.tm_hour as u8, minute: now.tm_min as u8, second: now.tm_sec as u8 }
    }

    pub fn in_minutes(self, minutes: u32) -> Self {
        let minutes = u32::from(self.hour) * 60 + u32::from(self.minute) + minutes;
        let day = (0..minutes / (24 * 60)).fold(self.day, |day, _| day.next());
        Self { day, hour: (minutes / 60 % 24) as u8, minute: (minutes % 60) as u8, ..self }
    }

    pub fn in_an_hour(self) -> Self {
        self.in_minutes(60)
    }

    pub(crate) fn minutes_since(self, earlier: Self) -> i64 {
        let minutes =
            |moment: Self| moment.day.number() * 24 * 60 + i64::from(moment.hour) * 60 + i64::from(moment.minute);
        minutes(self) - minutes(earlier)
    }

    pub(crate) fn seconds_since(self, earlier: Self) -> i64 {
        self.seconds() - earlier.seconds()
    }

    /// Since a moment long ago.
    pub(crate) fn seconds(self) -> i64 {
        let Self { day, hour, minute, second } = self;
        ((day.number() * 24 + i64::from(hour)) * 60 + i64::from(minute)) * 60 + i64::from(second)
    }

    /// For people, who know what day it is.
    pub(crate) fn brief(self, now: Self) -> String {
        let Self { day, hour, minute, .. } = self;
        match day {
            _ if day == now.day => format!("{hour:02}:{minute:02}"),
            _ if day == now.day.next() && (hour, minute) == (0, 0) => "midnight".to_string(),
            _ if day == now.day.next() => format!("tomorrow {hour:02}:{minute:02}"),
            _ if day.next() == now.day => format!("yesterday {hour:02}:{minute:02}"),
            _ => format!("{} {} {hour:02}:{minute:02}", day.day, day.month_name()),
        }
    }

    /// The day and the time at which something ends. Midnight belongs to the day before then, as 24:00.
    /// Such as `at 18:00`, `tomorrow at 14:05` or `on 25 December at 18:00`, to come behind a verb.
    pub(crate) fn when(self, now: Self) -> String {
        let Self { day, hour, minute, .. } = self;
        match day {
            _ if day == now.day => format!("at {hour:02}:{minute:02}"),
            _ if day == now.day.next() && (hour, minute) == (0, 0) => "at midnight".to_string(),
            _ if day == now.day.next() => format!("tomorrow at {hour:02}:{minute:02}"),
            _ => format!("on {} {} at {hour:02}:{minute:02}", day.day, day.month_name()),
        }
    }

    pub(crate) fn as_end(self) -> (Day, String) {
        match (self.hour, self.minute) {
            (0, 0) => (self.day.previous(), "24:00".to_string()),
            (hour, minute) => (self.day, format!("{hour:02}:{minute:02}")),
        }
    }

    /// `brief` for the end of a scheduled time, such as `24:00` for the coming midnight.
    pub(crate) fn brief_end(self, now: Self) -> String {
        match self.as_end() {
            (day, time) if day == now.day => time,
            (day, time) if day != self.day => format!("{} {time}", day.brief(now.day)),
            _ => self.brief(now),
        }
    }

    /// Such as `today 18:00`, or `2 January 2027 18:00` in another year.
    pub(crate) fn with_date(self, now: Self) -> String {
        format!("{} {:02}:{:02}", self.day.brief(now.day), self.hour, self.minute)
    }
}

/// Such as `45 s`, `12 min` or `3 h 5 min`.
pub(crate) fn duration(seconds: u64) -> String {
    let both = |large: u64, large_unit: &str, small: u64, small_unit: &str| match small {
        0 => format!("{large} {large_unit}"),
        _ => format!("{large} {large_unit} {small} {small_unit}"),
    };
    let (minutes, hours) = (seconds / 60, seconds / 3600);
    match seconds {
        0 => "under 1 s".to_string(),
        1..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes} min"),
        3600..86400 => both(hours, "h", minutes % 60, "min"),
        _ => both(hours / 24, "d", hours % 24, "h"),
    }
}

/// Such as of `30 min`, `3 h` or `7 days`.
pub(crate) fn minutes_of(text: &str) -> Option<u32> {
    let (number, unit) = text.split_once(' ')?;
    let minutes = match unit {
        "min" => 1,
        "h" => 60,
        "day" | "days" => 24 * 60,
        _ => return None,
    };
    number.parse::<u32>().ok()?.checked_mul(minutes).filter(|minutes| *minutes > 0)
}

impl Day {
    pub(crate) fn month_name(self) -> &'static str {
        const NAMES: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        NAMES[usize::from(self.month) - 1]
    }

    /// Such as `today`, `yesterday`, `20 December`, or `20 July 2025` in another year.
    pub(crate) fn brief(self, today: Self) -> String {
        match today.number() - self.number() {
            0 => "today".to_string(),
            1 => "yesterday".to_string(),
            -1 => "tomorrow".to_string(),
            _ if self.year == today.year => format!("{} {}", self.day, self.month_name()),
            _ => format!("{} {} {}", self.day, self.month_name(), self.year),
        }
    }

    /// For narrow columns, such as `26 Dec`.
    pub(crate) fn short(self) -> String {
        format!("{} {}", self.day, &self.month_name()[..3])
    }

    /// Such as `tomorrow`, or `on 26 December`.
    pub(crate) fn with_on(self, today: Self) -> String {
        let brief = self.brief(today);
        if (-1..=1).contains(&(today.number() - self.number())) { brief } else { format!("on {brief}") }
    }

    /// From 0 for Monday to 6 for Sunday.
    pub(crate) fn weekday(self) -> usize {
        (self.number() + 3).rem_euclid(7) as usize // day 0 was a Thursday
    }

    pub fn next(self) -> Self {
        if self.day < self.end_of_month().day { Self { day: self.day + 1, ..self } } else { self.next_month() }
    }

    pub(crate) fn previous(self) -> Self {
        if self.day > 1 {
            return Self { day: self.day - 1, ..self };
        }
        let (year, month) = if self.month == 1 { (self.year - 1, 12) } else { (self.year, self.month - 1) };
        Self { year, month, day: 1 }.end_of_month()
    }

    /// So many days later. None after the year 65535.
    pub(crate) fn in_days(self, days: i64) -> Option<Self> {
        // The other way round than `number`. Within 400 years, the leap days are taken out of the count first.
        let days_since = self.number() + days + 719_468;
        let (era, day_of_era) = (days_since.div_euclid(146_097), days_since.rem_euclid(146_097));
        let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let (month, year) = ((5 * day_of_year + 2) / 153, era * 400 + year_of_era);
        let day = (day_of_year - (153 * month + 2) / 5 + 1) as u8;
        let (year, month) = if month < 10 { (year, month + 3) } else { (year + 1, month - 9) };
        Some(Self { year: year.try_into().ok()?, month: month as u8, day })
    }

    /// An error for a day that isn't on any calendar, such as 2026-02-30. Files from before can have one.
    pub(crate) fn check(self) -> Result<(), String> {
        if self.in_days(0) == Some(self) {
            return Ok(());
        }
        Err(format!("There is no day {self}. That month ends on {}.", self.end_of_month()))
    }

    /// The last day of its month.
    pub(crate) fn end_of_month(self) -> Self {
        let first = Self { day: 1, ..self };
        Self { day: (self.next_month().number() - first.number()) as u8, ..self }
    }

    /// The first day of the next month.
    fn next_month(self) -> Self {
        if self.month == 12 {
            Self { year: self.year + 1, month: 1, day: 1 }
        } else {
            Self { month: self.month + 1, day: 1, ..self }
        }
    }

    /// Days since the first of January 1970, for finding out how far two days are apart.
    pub(crate) fn number(self) -> i64 {
        // Counts from March, so that the day that leap years add comes last. 400 years have 146,097 days.
        let (year, month) = (i64::from(self.year), i64::from(self.month));
        let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
        let day_of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        year * 365 + year / 4 - year / 100 + year / 400 + day_of_year - 719_468
    }
}

impl FromStr for Day {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.splitn(3, '-').map(|part| part.parse::<u16>().map_err(|_| Invalid));
        let mut part = || parts.next().ok_or(Invalid)?;
        let (year, month, day) = (part()?, part()?, part()?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err(Invalid);
        }
        Ok(Self { year, month: month as u8, day: day as u8 })
    }
}

impl fmt::Display for Day {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Such as of `7`, `2026-12-01` or `2026-12-01 to 2026-12-10`.
impl FromStr for Days {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let Ok(number) = text.parse::<u32>() {
            return if number > 0 { Ok(Self::Last(number)) } else { Err(Invalid) };
        }
        let (first, last) = text.split_once(" to ").unwrap_or((text, text));
        Ok(Self::between(first.parse()?, last.parse()?))
    }
}

impl fmt::Display for Days {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Last(number) => write!(formatter, "{number}"),
            Self::Between(first, last) if first == last => write!(formatter, "{first}"),
            Self::Between(first, last) => write!(formatter, "{first} to {last}"),
        }
    }
}

impl FromStr for Moment {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (day, time) = text.split_once(' ').ok_or(Invalid)?;
        let parts = time.split(':').map(|part| part.parse().map_err(|_| Invalid)).collect::<Result<Vec<u8>, _>>()?;
        let (hour, minute, second) = match parts[..] {
            [hour, minute] => (hour, minute, 0),
            [hour, minute, second] => (hour, minute, second),
            _ => return Err(Invalid),
        };
        let is_time = hour < 24 && minute < 60 && second <= 60; // there are leap seconds
        if is_time { Ok(Self { day: day.parse()?, hour, minute, second }) } else { Err(Invalid) }
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {:02}:{:02}:{:02}", self.day, self.hour, self.minute, self.second)
    }
}
