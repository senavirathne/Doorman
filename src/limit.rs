//! How much data a profile may use, or an app or a site in it.

use std::fmt;
use std::str::FromStr;

use crate::calendar::minutes_of;
use crate::{App, AppPath, Day, End, Host, Invalid, Moment, ProfileName, Site, size, typed_site};

const UNITS: [(&str, f64); 4] = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("KB", 1e3)];

/// Such as of `1.5 GB`, or of `1.5 gb`.
pub(crate) fn bytes_of(number: &str, unit: &str) -> Option<u64> {
    let (_, unit) = UNITS.iter().find(|(name, _)| name.eq_ignore_ascii_case(unit))?;
    let bytes = (number.parse::<f64>().ok()? * unit).round();
    (1.0..1e18).contains(&bytes).then_some(bytes as u64)
}

/// `bytes_of` reads it.
pub(crate) fn amount(bytes: u64) -> String {
    let bytes = bytes as f64;
    let (unit, size) = UNITS.iter().find(|(_, size)| bytes >= *size).unwrap_or(&UNITS[3]);
    format!("{} {unit}", bytes / size)
}

/// Such as `500 MB a day`, or `1 GB from 2026-12-23 14:05 until 2026-12-24 14:05`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub bytes: u64,
    pub period: Period,
    /// What was used before this doesn't count.
    pub from: Option<Moment>,
    /// Then there is no limit any more.
    pub until: Option<Moment>,
}

/// When the count starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Month,
    /// Never, because the limit is for everything between its start and its end.
    Total,
}

/// What someone asks for, such as `1 GB for 24 h`, `2 GB until midnight` or `500 MB a day for 7 days`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewLimit {
    bytes: u64,
    period: Period,
    end: Option<NewEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NewEnd {
    AfterMinutes(u32),
    /// The next time that clocks show this.
    Clock {
        hour: u8,
        minute: u8,
    },
    At(Moment),
}

/// The part of the data that a limit is about: what an app exchanges with a site, or either with any.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Part {
    pub app: App,
    pub site: Host,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitUse {
    pub part: Part,
    /// In bytes, since the limit counts.
    pub used: u64,
    pub limit: Limit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    #[default]
    Below,
    /// Time for a warning: four fifths are used.
    Near,
    Reached,
}

impl LimitUse {
    pub(crate) fn stage(&self) -> Stage {
        match self.used {
            used if used >= self.limit.bytes => Stage::Reached,
            used if used >= self.limit.bytes / 5 * 4 => Stage::Near,
            _ => Stage::Below,
        }
    }

    /// The title and the text for the person at the Mac. None below the limit.
    pub(crate) fn notice(&self, profile: &ProfileName, now: Moment) -> Option<(String, String)> {
        let Self { part, used, limit } = self;
        let is_for_everything = part.is_everything();
        let who = if is_for_everything { format!("The profile {profile}") } else { part.label() };
        let until = limit.next(now);
        Some(match self.stage() {
            Stage::Below => return None,
            Stage::Near => (
                format!("Doorman: {who} has used {} of {} {}", size(*used), size(limit.bytes), limit.span(now)),
                if is_for_everything {
                    "At the limit, apps can’t connect to the internet any more.".to_string()
                } else {
                    "At the limit, Doorman blocks it.".to_string()
                },
            ),
            Stage::Reached => (
                format!("Doorman: {who} has reached its limit of {}", limit.amount()),
                if is_for_everything {
                    format!(
                        "Apps can’t connect to the internet until {until}. To go on now, raise the limit or use another profile."
                    )
                } else {
                    format!("Doorman blocks it until {until}. To go on now, raise the limit.")
                },
            ),
        })
    }
}

/// Reads a limit, or what is used of one, that can have in front what it is about. Without that, it is about all data.
pub(crate) fn with_part<T: FromStr<Err = Invalid>>(text: &str) -> Result<(Part, T), Invalid> {
    if let Ok(limit) = text.parse() {
        return Ok((Part::EVERYTHING, limit));
    }
    // An app's path can hold spaces.
    let mut splits = text.match_indices(' ').map(|(index, _)| (&text[..index], &text[index + 1..]));
    splits.find_map(|(part, limit)| limit.parse().ok().map(|limit| Ok((part.parse()?, limit)))).unwrap_or(Err(Invalid))
}

impl Part {
    pub const EVERYTHING: Self = Self { app: App::Any, site: Host::Any };

    pub(crate) fn is_everything(&self) -> bool {
        *self == Self::EVERYTHING
    }

    /// Whether what an app exchanges with a host belongs to it. Without a host, it belongs to no site.
    pub(crate) fn covers(&self, app: &AppPath, host: Option<&Host>) -> bool {
        self.app.includes(app) && host.map_or(self.site == Host::Any, |host| self.site.covers(host))
    }

    /// What people call it, such as `YouTube`, `Mail` or `YouTube in Safari`. If the app has the name of a site, it is such
    /// as `Dropbox app`.
    pub(crate) fn label(&self) -> String {
        match self {
            Self { app: App::Any, site } => site.label(),
            Self { app, site: Host::Any } if Site::named(app.name()).is_some() => format!("{} app", app.name()),
            Self { app, site: Host::Any } => app.name().to_string(),
            Self { app, site } => format!("{} in {}", site.label(), app.name()),
        }
    }

    /// As arguments of the `doorman` command.
    pub(crate) fn words(&self) -> Vec<String> {
        match self {
            Self { app: App::Any, site: Host::Any } => Vec::new(),
            Self { app: App::Any, site } => vec![site.to_string()],
            Self { app, site: Host::Any } => vec![app.to_string()],
            Self { app, site } => vec![app.to_string(), site.to_string()],
        }
    }
}

impl Limit {
    const LONGEST: u32 = 366 * 24 * 60;

    /// Where the count began, if that was in the present day or month. None if all of that counts.
    pub(crate) fn start(&self, today: Day) -> Option<Moment> {
        self.from.filter(|from| match self.period {
            Period::Day => from.day == today,
            Period::Month => (from.day.year, from.day.month) == (today.year, today.month),
            Period::Total => true,
        })
    }

    /// What counts now, such as `today` or `since 14:05`.
    pub(crate) fn span(&self, now: Moment) -> String {
        match (self.start(now.day), self.period) {
            (Some(start), _) => format!("since {}", start.brief(now)),
            (None, Period::Month) => "this month".to_string(),
            (None, _) => "today".to_string(),
        }
    }

    /// The day on which the count starts again. None if the limit ends before that.
    fn renewal(&self, now: Moment) -> Option<Day> {
        let day = match self.period {
            Period::Day => now.day.next(),
            Period::Month => now.day.end_of_month().next(),
            Period::Total => return None,
        };
        Some(day).filter(|day| self.until.is_none_or(|end| end.day >= *day))
    }

    /// When apps can connect again once the limit is reached.
    pub(crate) fn next(&self, now: Moment) -> String {
        match (self.renewal(now), self.period) {
            (Some(_), Period::Month) => "next month".to_string(),
            (Some(_), _) => "tomorrow".to_string(),
            (None, _) => self.until.map(|end| end.brief(now)).unwrap_or_default(),
        }
    }

    /// What comes after the present count, such as `Ends tomorrow at 14:05` or `Renews at midnight`.
    pub(crate) fn outlook(&self, now: Moment) -> String {
        let end = self.until.map(|end| end.when(now));
        let renewal = self.renewal(now).map(|day| match day {
            _ if day == now.day.next() => "at midnight".to_string(),
            _ => format!("on {} {}", day.day, day.month_name()),
        });
        match (renewal, end) {
            (Some(renewal), None) => format!("Renews {renewal}"),
            (Some(renewal), Some(end)) => format!("Renews {renewal}, ends {end}"),
            (None, end) => format!("Ends {}", end.unwrap_or_default()),
        }
    }

    pub(crate) fn has_ended(&self, now: Moment) -> bool {
        self.until.is_some_and(|end| end <= now)
    }

    /// Such as `1 GB a day` or `1 GB`.
    pub(crate) fn amount(&self) -> String {
        format!("{}{}", self.size(), self.period)
    }

    /// Such as `1 GB`.
    pub(crate) fn size(&self) -> String {
        amount(self.bytes)
    }

    /// From its start to its end, such as `24 h` or `7 days`.
    pub(crate) fn duration(&self) -> Option<String> {
        let minutes = self.until?.minutes_since(self.from?);
        Some(match (minutes / (24 * 60), minutes % (24 * 60)) {
            (days @ 2.., 0) => format!("{days} days"),
            _ if minutes % 60 == 0 => format!("{} h", minutes / 60),
            _ => format!("{minutes} min"),
        })
    }

    /// What someone asks for behind the amount to get the same again, such as `for 24 h` or `a day until midnight`.
    pub(crate) fn time(&self) -> String {
        let is_midnight =
            |from: Moment, end: Moment| end == Moment { day: from.day.next(), hour: 0, minute: 0, second: 0 };
        let end = match (self.from, self.until) {
            (_, None) => String::new(),
            (Some(from), Some(end)) if is_midnight(from, end) => " until midnight".to_string(),
            (_, Some(end)) => match self.duration().filter(|time| !time.ends_with("min")) {
                Some(time) => format!(" for {time}"),
                None => format!(" until {}", End::At(end)),
            },
        };
        format!("{}{end}", self.period).trim_start().to_string()
    }
}

impl NewLimit {
    /// What someone has used before comes on top, because it counts from now on.
    pub fn starting(self, now: Moment) -> Limit {
        let this_minute = Moment { second: 0, ..now };
        let until = self.end.map(|end| match end {
            NewEnd::AfterMinutes(minutes) => this_minute.in_minutes(minutes),
            NewEnd::Clock { hour, minute } => {
                let today = Moment { hour, minute, ..this_minute };
                if today > now { today } else { Moment { day: now.day.next(), ..today } }
            }
            NewEnd::At(moment) => moment,
        });
        // With its second, because the same limit can start again within a minute.
        Limit { bytes: self.bytes, period: self.period, from: Some(now), until }
    }
}

/// What someone would ask for to have the same end.
impl From<Limit> for NewLimit {
    fn from(Limit { bytes, period, until, .. }: Limit) -> Self {
        Self { bytes, period, end: until.map(NewEnd::At) }
    }
}

/// Reads the start of a limit, such as `1 GB` or `500 MB a day`.
fn amount_and_period(text: &str) -> Result<(u64, Period), Invalid> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (number, unit, period) = match words[..] {
        [number, unit] => (number, unit, Period::Total),
        [number, unit, "a", "day"] => (number, unit, Period::Day),
        [number, unit, "a", "month"] => (number, unit, Period::Month),
        _ => return Err(Invalid),
    };
    Ok((bytes_of(number, unit).ok_or(Invalid)?, period))
}

fn split_at<'a>(text: &'a str, word: &str) -> (&'a str, Option<&'a str>) {
    text.split_once(word).map_or((text, None), |(text, rest)| (text, Some(rest)))
}

impl FromStr for Limit {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (text, until) = split_at(text, " until ");
        let (text, from) = split_at(text, " from ");
        let (bytes, period) = amount_and_period(text)?;
        if period == Period::Total && (from.is_none() || until.is_none()) {
            return Err(Invalid);
        }
        Ok(Self { bytes, period, from: from.map(str::parse).transpose()?, until: until.map(str::parse).transpose()? })
    }
}

impl FromStr for NewLimit {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (text, until) = split_at(text, " until ");
        let (text, time) = split_at(text, " for ");
        let (bytes, period) = amount_and_period(text)?;
        let end = match (time, until) {
            (Some(_), Some(_)) => return Err(Invalid),
            (None, None) if period == Period::Total => return Err(Invalid),
            (None, None) => None,
            (Some(time), None) => {
                Some(minutes_of(time).filter(|time| *time <= Limit::LONGEST).map(NewEnd::AfterMinutes).ok_or(Invalid)?)
            }
            (None, Some(until)) => Some(until.parse()?),
        };
        Ok(Self { bytes, period, end })
    }
}

impl FromStr for NewEnd {
    type Err = Invalid;

    /// Such as `midnight`, `18:00` or `2026-12-24 18:00`.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        if text == "midnight" {
            return Ok(Self::Clock { hour: 0, minute: 0 });
        }
        if text.contains(' ') {
            return text.parse().map(Self::At);
        }
        let Moment { hour, minute, .. } = format!("2000-01-01 {text}").parse()?; // any day will do
        Ok(Self::Clock { hour, minute })
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.amount())?;
        self.from.map_or(Ok(()), |from| match from.second {
            0 => write!(formatter, " from {}", End::At(from)),
            _ => write!(formatter, " from {from}"),
        })?;
        self.until.map_or(Ok(()), |until| write!(formatter, " until {}", End::At(until)))
    }
}

/// As someone would type it.
impl fmt::Display for NewLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}{}", amount(self.bytes), self.period)?;
        match self.end {
            None => Ok(()),
            Some(NewEnd::AfterMinutes(minutes)) => match (minutes / (24 * 60), minutes % (24 * 60), minutes % 60) {
                (days @ 2.., 0, _) => write!(formatter, " for {days} days"),
                (_, _, 0) => write!(formatter, " for {} h", minutes / 60),
                _ => write!(formatter, " for {minutes} min"),
            },
            Some(NewEnd::Clock { hour: 0, minute: 0 }) => formatter.write_str(" until midnight"),
            Some(NewEnd::Clock { hour, minute }) => write!(formatter, " until {hour:02}:{minute:02}"),
            Some(NewEnd::At(moment)) => write!(formatter, " until {}", End::At(moment)),
        }
    }
}

impl fmt::Display for Period {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Day => " a day",
            Self::Month => " a month",
            Self::Total => "",
        })
    }
}

/// Without the site.
struct Used(u64, Limit);

impl FromStr for Used {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (used, limit) = text.split_once(' ').ok_or(Invalid)?;
        Ok(Self(used.parse().map_err(|_| Invalid)?, limit.parse()?))
    }
}

impl FromStr for LimitUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (part, Used(used, limit)) = with_part(text)?;
        Ok(Self { part, used, limit })
    }
}

impl fmt::Display for LimitUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { part, used, limit } = self;
        if !part.is_everything() {
            write!(formatter, "{part} ")?;
        }
        write!(formatter, "{used} {limit}")
    }
}

impl FromStr for Part {
    type Err = Invalid;

    /// Such as `/Applications/Google Chrome.app site:youtube.com`, with a `*` for any. A site can also come alone, as
    /// someone would type it. An app can't, because its path can hold spaces.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (app, site) = match text.rsplit_once(' ') {
            Some((app, site)) => (app.parse()?, site),
            None => (App::Any, text),
        };
        Ok(Self { app, site: if site == "*" { Host::Any } else { typed_site(site)? } })
    }
}

impl fmt::Display for Part {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self { app: App::Any, site } => write!(formatter, "{site}"),
            Self { app, site } => write!(formatter, "{app} {site}"),
        }
    }
}
