//! How fast apps download. A moving average tells a large file from a picture, which is there in a moment.

use std::collections::{HashMap, VecDeque};
use std::ops::AddAssign;
use std::str::FromStr;
use std::time::Instant;
use std::{fmt, mem};

use crate::{AppPath, Connection, Destination, Invalid, Rule};

/// Fewer bytes in a second only say that a connection is still there.
const A_DOWNLOAD: u64 = 1_000;

/// How many seconds a moving average covers, up to ten minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AveragedOver(u16);

impl AveragedOver {
    const LONGEST: u16 = 600;

    pub fn seconds(self) -> u64 {
        self.0.into()
    }
}

impl Default for AveragedOver {
    fn default() -> Self {
        Self(5)
    }
}

/// The bytes that an app has downloaded from a place in each of the last seconds, the latest first.
#[derive(Default)]
pub(crate) struct LastSeconds(VecDeque<u64>);

impl LastSeconds {
    /// In bytes a second.
    pub(crate) fn average(&self, over: AveragedOver) -> u64 {
        self.0.iter().take(over.0.into()).sum::<u64>() / over.seconds()
    }
}

/// What has arrived, and in how many seconds. Those without a download don't count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Downloaded {
    pub bytes: u64,
    pub seconds: u64,
    /// In the fastest of these seconds. Zero if nobody has noted that.
    pub most: u64,
}

impl Downloaded {
    /// On average, in bytes a second. Zero without a download.
    pub fn speed(self) -> u64 {
        let average = self.bytes.checked_div(self.seconds).unwrap_or_default();
        // The bytes also have what comes in between the downloads, a few at a time.
        if self.most > 0 { average.min(self.most) } else { average }
    }

    /// The highest one, in bytes a second. Older versions didn't note it, so theirs is the average.
    pub fn max_speed(self) -> u64 {
        if self.has_max_speed() { self.most } else { self.speed() }
    }

    /// Whether somebody has noted the highest speed. Without a download, that is zero.
    pub fn has_max_speed(self) -> bool {
        self.most > 0 || self.speed() == 0
    }
}

impl AddAssign for Downloaded {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.seconds += other.seconds;
        self.most = self.most.max(other.most);
    }
}

/// Measures how fast the apps download from each place, over all of their connections there.
pub(crate) struct Gauges {
    places: HashMap<(AppPath, Destination), Gauge>,
    /// When this second began. On a busy Mac, it takes longer.
    second: Instant,
}

/// Counts bytes.
struct Gauge {
    /// One of the connections that share it.
    connection: Connection,
    this_second: u64,
    before: LastSeconds,
}

impl Default for Gauges {
    fn default() -> Self {
        Self { places: HashMap::new(), second: Instant::now() }
    }
}

impl Gauges {
    pub(crate) fn add(&mut self, connection: &Connection, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let new = || Gauge { connection: connection.clone(), this_second: 0, before: LastSeconds::default() };
        self.places.entry(place(connection)).or_insert_with(new).this_second += bytes;
    }

    /// Up to now, in bytes a second.
    pub(crate) fn speed(&self, connection: &Connection) -> u64 {
        const SECONDS: usize = 5;
        self.places.get(&place(connection)).map_or(0, |Gauge { this_second, before, .. }| {
            (this_second + before.0.iter().take(SECONDS - 1).sum::<u64>()) / SECONDS as u64
        })
    }

    /// How fast the app downloads from there in this second, in bytes. None without a download.
    pub(crate) fn download(&self, connection: &Connection) -> Option<u64> {
        let bytes = self.places.get(&place(connection))?.this_second;
        let seconds = self.second.elapsed().as_secs_f64().max(1.0);
        (bytes >= A_DOWNLOAD).then_some((bytes as f64 / seconds) as u64)
    }

    /// Begins from zero for what the rule is about.
    pub(crate) fn forget(&mut self, rule: &Rule) {
        self.places.retain(|_, gauge| !rule.matches(&gauge.connection));
    }

    /// Begins another second, and forgets the places without a download.
    pub(crate) fn turn(&mut self) {
        self.second = Instant::now();
        self.places.retain(|_, Gauge { this_second, before: LastSeconds(before), .. }| {
            before.push_front(mem::take(this_second));
            before.truncate(AveragedOver::LONGEST.into());
            before.iter().any(|bytes| *bytes > 0)
        });
    }

    /// What has arrived from each place.
    pub(crate) fn all(&self) -> impl Iterator<Item = (&Connection, &LastSeconds)> + Clone {
        self.places.values().map(|gauge| (&gauge.connection, &gauge.before))
    }
}

/// A host can have many addresses.
fn place(connection: &Connection) -> (AppPath, Destination) {
    (connection.app.clone(), Destination::of(connection))
}

impl FromStr for AveragedOver {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        text.parse().ok().filter(|seconds| (1..=Self::LONGEST).contains(seconds)).map(Self).ok_or(Invalid)
    }
}

impl fmt::Display for AveragedOver {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
