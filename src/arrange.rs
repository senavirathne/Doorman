//! How the lines of a report are put in order and in groups.

use std::cmp::Reverse;
use std::fmt;
use std::str::FromStr;

use crate::report::cell;
use crate::{AveragedOver, Countries, Country, DownloadSpeed, Filter, Invalid, Moment, Site, Summary};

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
    Times,
    Data,
    Speed,
    #[default]
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    App,
    Site,
    Country,
}

/// Lines that belong together, and their sums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub lines: Vec<Summary>,
    pub count: u64,
    pub sent: u64,
    pub received: u64,
    /// The highest one of any line.
    pub top_speed: DownloadSpeed,
    pub speed: DownloadSpeed,
    pub last: Moment,
}

/// What a line or a group can be sorted by.
struct Facts {
    program: String,
    site: String,
    times: u64,
    data: u64,
    top_speed: DownloadSpeed,
    last: Moment,
}

impl Column {
    pub(crate) const ALL: [Self; 6] = [Self::Program, Self::Site, Self::Times, Self::Data, Self::Speed, Self::Last];
}

impl GroupBy {
    pub(crate) const ALL: [Self; 3] = [Self::App, Self::Site, Self::Country];
}

impl Order {
    fn sort<T>(self, items: &mut [T], speed_over: AveragedOver, facts: impl Fn(&T) -> Facts) {
        items.sort_by_cached_key(|item| {
            let Facts { program, site, times, data, top_speed, last } = facts(item);
            let (name, number, time) = match self.column {
                Column::Program => (program.to_lowercase(), 0, None),
                Column::Site => (site, 0, None),
                Column::Times => (String::new(), times, None),
                Column::Data => (String::new(), data, None),
                Column::Speed => (String::new(), top_speed.over(speed_over), None),
                Column::Last => (String::new(), 0, Some(last)),
            };
            (name, Reverse(number), Reverse(time))
        });
        if self.is_reversed {
            items.reverse();
        }
    }
}

pub(crate) fn sort(lines: &mut [Summary], filter: &Filter) {
    filter.order.sort(lines, filter.speed_over, |line| Facts {
        program: line.latest.program.name().to_string(),
        site: line.place.to_string(),
        times: line.count,
        data: line.sent + line.received,
        top_speed: line.top_speed,
        last: line.last,
    });
}

/// Puts the lines into groups. Both keep the filter's order.
pub fn group(lines: Vec<Summary>, by: GroupBy, countries: &Countries, filter: &Filter) -> Vec<Group> {
    let mut groups = Vec::<Group>::new();
    for line in lines {
        let name = name(&line, by, countries);
        let index = groups.iter().position(|group| group.name == name).unwrap_or_else(|| {
            let (top_speed, speed) = Default::default();
            groups.push(Group {
                name,
                lines: Vec::new(),
                count: 0,
                sent: 0,
                received: 0,
                top_speed,
                speed,
                last: line.last,
            });
            groups.len() - 1
        });
        let group = &mut groups[index];
        group.count += line.count;
        group.sent += line.sent;
        group.received += line.received;
        group.speed = group.speed + line.speed;
        group.top_speed = group.top_speed.max(line.top_speed).max(group.speed);
        group.last = group.last.max(line.last);
        group.lines.push(line);
    }
    filter.order.sort(&mut groups, filter.speed_over, |group| Facts {
        program: group.name.clone(),
        site: group.name.to_lowercase(),
        times: group.count,
        data: group.sent + group.received,
        top_speed: group.top_speed,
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
        GroupBy::Country => {
            let country = countries.find(line.latest.address.ip());
            country.map_or("Local network or unknown", Country::name).to_string()
        }
    }
}

/// A table for a spreadsheet, with a line for each group.
pub fn groups_csv(groups: &[Group], by: GroupBy, speed_over: AveragedOver) -> String {
    let lines = groups.iter().map(|Group { name, count, sent, received, top_speed, last, .. }| {
        let speed = top_speed.over(speed_over) as f64 * 8.0 / 1e6;
        format!("{},{count},{sent},{received},{speed:.2},{last}\n", cell(name.clone()))
    });
    let titles = format!("{by},connections,sent bytes,received bytes,Mbit/s in the fastest {speed_over} s,last\n");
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
            Self::Times => "times",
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
            Self::Country => "country",
        })
    }
}
