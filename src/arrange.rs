//! How the lines of a report are put in order and in groups.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::report::{cell, megabits, speed, speed_title};
use crate::{
    Action, AveragedOver, Countries, Country, DownloadSpeed, Downloaded, Filter, Invalid, Moment, OpenTimes, Site,
    Summary,
};

/// What comes first: names from A to Z, the largest numbers and the latest connections, or the other way round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub column: Column,
    pub is_reversed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    Program,
    Site,
    Country,
    Times,
    /// How long it was connected.
    Duration,
    Data,
    Speed,
    #[default]
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    App,
    Site,
    /// Or the address, if it has no name.
    Host,
    Country,
    /// `Filter::by_day` keeps the days apart.
    Date,
    /// Whether Doorman allowed it.
    Decision,
}

/// Lines that belong together, and their sums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub lines: Vec<Summary>,
    /// By name.
    pub countries: BTreeSet<&'static str>,
    pub count: u64,
    pub open_times: OpenTimes,
    pub sent: u64,
    pub received: u64,
    pub downloaded: Downloaded,
    /// The highest one of any line.
    pub top_speed: DownloadSpeed,
    pub speed: DownloadSpeed,
    pub last: Moment,
}

/// What a line or a group can be sorted by.
struct Facts {
    program: String,
    site: String,
    country: Option<&'static str>,
    times: u64,
    seconds: u64,
    data: u64,
    speed: u64,
    last: Moment,
}

impl Column {
    pub(crate) const ALL: [Self; 8] =
        [Self::Program, Self::Site, Self::Country, Self::Times, Self::Duration, Self::Data, Self::Speed, Self::Last];
}

impl GroupBy {
    pub(crate) const ALL: [Self; 6] = [Self::App, Self::Site, Self::Host, Self::Country, Self::Date, Self::Decision];
}

impl Order {
    fn sort<T>(self, items: &mut [T], facts: impl Fn(&T) -> Facts) {
        items.sort_by_cached_key(|item| {
            let Facts { program, site, country, times, seconds, data, speed, last } = facts(item);
            let (name, number, time) = match self.column {
                Column::Program => (Some(program.to_lowercase()), 0, None),
                Column::Site => (Some(site), 0, None),
                Column::Country => (country.map(str::to_string), 0, None),
                Column::Times => (None, times, None),
                Column::Duration => (None, seconds, None),
                Column::Data => (None, data, None),
                Column::Speed => (None, speed, None),
                Column::Last => (None, 0, Some(last)),
            };
            (name.is_none(), name, Reverse(number), Reverse(time)) // what has no country comes last
        });
        if self.is_reversed {
            items.reverse();
        }
    }
}

pub(crate) fn sort(lines: &mut [Summary], countries: &Countries, filter: &Filter) {
    filter.order.sort(lines, |line| Facts {
        program: line.latest.program.name().to_string(),
        site: line.place.to_string(),
        country: line.country(countries).map(Country::name),
        times: line.count,
        seconds: line.open_times.seconds().unwrap_or_default(),
        data: line.sent + line.received,
        speed: speed(line.downloaded, line.top_speed, filter.speed_over),
        last: line.last,
    });
}

/// Puts the lines into groups. Both keep the filter's order.
pub fn group(lines: Vec<Summary>, by: GroupBy, countries: &Countries, filter: &Filter) -> Vec<Group> {
    let mut groups = Vec::<Group>::new();
    for line in lines {
        let name = name(&line, by, countries);
        let index = groups.iter().position(|group| group.name == name).unwrap_or_else(|| {
            let (downloaded, top_speed, speed) = Default::default();
            groups.push(Group {
                name,
                lines: Vec::new(),
                countries: BTreeSet::new(),
                count: 0,
                open_times: OpenTimes::default(),
                sent: 0,
                received: 0,
                downloaded,
                top_speed,
                speed,
                last: line.last,
            });
            groups.len() - 1
        });
        let group = &mut groups[index];
        group.countries.extend(line.country(countries).map(Country::name));
        group.count += line.count;
        group.open_times.extend(&line.open_times);
        group.sent += line.sent;
        group.received += line.received;
        group.downloaded += line.downloaded;
        group.speed = group.speed + line.speed;
        group.top_speed = group.top_speed.max(line.top_speed).max(group.speed);
        group.last = group.last.max(line.last);
        group.lines.push(line);
    }
    filter.order.sort(&mut groups, |group| Facts {
        program: group.name.clone(),
        site: group.name.to_lowercase(),
        country: group.countries.first().copied(),
        times: group.count,
        seconds: group.open_times.seconds().unwrap_or_default(),
        data: group.sent + group.received,
        speed: speed(group.downloaded, group.top_speed, filter.speed_over),
        last: group.last,
    });
    groups
}

fn name(line: &Summary, by: GroupBy, countries: &Countries) -> String {
    match by {
        GroupBy::App => line.latest.program.bundle().name().to_string(),
        GroupBy::Site => match &line.latest.host {
            Some(host) => Site::of(host).name,
            None => "Without a name".to_string(),
        },
        GroupBy::Host => line.place.to_string(),
        GroupBy::Country => line.country(countries).map_or("Local network or unknown", Country::name).to_string(),
        GroupBy::Date => format!("{} {} {}", line.last.day.day, line.last.day.month_name(), line.last.day.year),
        GroupBy::Decision => match line.latest.action {
            Action::Allow => "Allowed".to_string(),
            Action::Block => "Blocked".to_string(),
        },
    }
}

/// A table for a spreadsheet, with a line for each group.
pub fn groups_csv(groups: &[Group], by: GroupBy, speed_over: Option<AveragedOver>) -> String {
    let lines = groups.iter().map(|group| {
        let Group { name, count, open_times, sent, received, downloaded, top_speed, last, .. } = group;
        let speed = megabits(speed(*downloaded, *top_speed, speed_over));
        let seconds = open_times.seconds().map(|seconds| seconds.to_string()).unwrap_or_default();
        format!("{},{count},{seconds},{sent},{received},{speed},{last}\n", cell(name.clone()))
    });
    let speed = speed_title(speed_over);
    let titles = format!("{by},connections,seconds open,sent bytes,received bytes,{speed},last\n");
    [titles].into_iter().chain(lines).collect()
}

impl FromStr for Order {
    type Err = Invalid;

    /// A minus stands for the other way round.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (name, is_reversed) = text.strip_prefix('-').map_or((text, false), |name| (name, true));
        Ok(Self { column: name.parse()?, is_reversed })
    }
}

impl fmt::Display for Order {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}{}", if self.is_reversed { "-" } else { "" }, self.column)
    }
}

impl FromStr for Column {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::ALL.into_iter().find(|column| column.to_string() == text).ok_or(Invalid)
    }
}

impl fmt::Display for Column {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Program => "program",
            Self::Site => "site",
            Self::Country => "country",
            Self::Times => "times",
            Self::Duration => "duration",
            Self::Data => "data",
            Self::Speed => "speed",
            Self::Last => "last",
        })
    }
}

impl FromStr for GroupBy {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::ALL.into_iter().find(|by| by.to_string() == text).ok_or(Invalid)
    }
}

impl fmt::Display for GroupBy {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::App => "app",
            Self::Site => "site",
            Self::Host => "host",
            Self::Country => "country",
            Self::Date => "date",
            Self::Decision => "decision",
        })
    }
}
