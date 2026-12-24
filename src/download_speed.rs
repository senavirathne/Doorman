//! How fast apps download. A moving average tells a large file from a picture, which is there in a moment.

use std::collections::{HashMap, VecDeque};
use std::ops::{Add, AddAssign};
use std::str::FromStr;
use std::{array, fmt, mem};

use crate::{AppPath, Connection, Destination, Invalid, Rule};

/// The seconds that an average can cover.
const CHOICES: [u64; 4] = [5, 10, 30, 60];
/// Fewer bytes in a second only say that a connection is still there.
const A_DOWNLOAD: u64 = 1_000;

/// How many seconds a moving average covers: 5, 10, 30 or 60.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AveragedOver(usize);

impl AveragedOver {
    pub fn choices() -> impl Iterator<Item = Self> {
        (0..CHOICES.len()).map(Self)
    }

    pub fn seconds(self) -> u64 {
        CHOICES[self.0]
    }
}

/// In bytes a second, over each of the choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownloadSpeed([u64; CHOICES.len()]);

impl DownloadSpeed {
    pub fn over(self, time: AveragedOver) -> u64 {
        self.0[time.0]
    }

    /// The higher speed for each choice.
    pub(crate) fn max(self, other: Self) -> Self {
        Self(array::from_fn(|index| self.0[index].max(other.0[index])))
    }
}

impl Add for DownloadSpeed {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(array::from_fn(|index| self.0[index] + other.0[index]))
    }
}

/// What has arrived, and in how many seconds. Those without a download don't count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Downloaded {
    pub bytes: u64,
    pub seconds: u64,
}

impl Downloaded {
    /// On average, in bytes a second. Zero without a download.
    pub fn speed(self) -> u64 {
        self.bytes.checked_div(self.seconds).unwrap_or_default()
    }
}

impl AddAssign for Downloaded {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.seconds += other.seconds;
    }
}

/// Measures how fast the apps download from each place, over all of their connections there.
#[derive(Default)]
pub(crate) struct Gauges(HashMap<(AppPath, Destination), Gauge>);

/// Counts bytes.
struct Gauge {
    /// One of the connections that share it.
    connection: Connection,
    this_second: u64,
    /// The latest comes first.
    seconds_before: VecDeque<u64>,
}

impl Gauges {
    pub(crate) fn add(&mut self, connection: &Connection, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let new = || Gauge { connection: connection.clone(), this_second: 0, seconds_before: VecDeque::new() };
        self.0.entry(place(connection)).or_insert_with(new).this_second += bytes;
    }

    /// The speed up to now.
    pub(crate) fn speed(&self, connection: &Connection) -> DownloadSpeed {
        self.0.get(&place(connection)).map(Gauge::speed).unwrap_or_default()
    }

    /// Whether the app downloads from there in this second.
    pub(crate) fn is_download(&self, connection: &Connection) -> bool {
        self.0.get(&place(connection)).is_some_and(|gauge| gauge.this_second >= A_DOWNLOAD)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = (Connection, DownloadSpeed)> {
        self.0.values().map(|gauge| (gauge.connection.clone(), gauge.speed()))
    }

    /// Begins from zero for what the rule is about.
    pub(crate) fn forget(&mut self, rule: &Rule) {
        self.0.retain(|_, gauge| !rule.matches(&gauge.connection));
    }

    /// Begins another second, and forgets the places without a download.
    pub(crate) fn turn(&mut self) {
        self.0.retain(|_, Gauge { this_second, seconds_before, .. }| {
            seconds_before.push_front(mem::take(this_second));
            seconds_before.truncate(CHOICES[CHOICES.len() - 1] as usize);
            seconds_before.iter().any(|bytes| *bytes > 0)
        });
    }
}

impl Gauge {
    fn speed(&self) -> DownloadSpeed {
        let before = |seconds: u64| self.seconds_before.iter().take(seconds as usize - 1).sum::<u64>();
        DownloadSpeed(CHOICES.map(|seconds| (self.this_second + before(seconds)) / seconds))
    }
}

/// A host can have many addresses.
fn place(connection: &Connection) -> (AppPath, Destination) {
    (connection.app.clone(), Destination::of(connection))
}

impl FromStr for AveragedOver {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::choices().find(|choice| choice.seconds().to_string() == text).ok_or(Invalid)
    }
}

impl fmt::Display for AveragedOver {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.seconds().fmt(formatter)
    }
}

impl FromStr for DownloadSpeed {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if text == "-" {
            return Ok(Self::default());
        }
        let speeds = text.split(',').map(|speed| speed.parse().map_err(|_| Invalid)).collect::<Result<Vec<_>, _>>()?;
        speeds.try_into().map(Self).map_err(|_| Invalid)
    }
}

/// A dash stands for no download.
impl fmt::Display for DownloadSpeed {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let speeds = self.0.map(|speed| speed.to_string()).join(",");
        formatter.write_str(if *self == Self::default() { "-" } else { &speeds })
    }
}
