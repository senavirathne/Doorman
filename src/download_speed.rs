//! How fast apps download, as a moving average. That tells a large file from a picture, which is there in a moment.

use std::collections::{HashMap, VecDeque};
use std::ops::Add;
use std::str::FromStr;
use std::{array, fmt, mem};

use crate::{AppPath, Destination, Invalid};

/// The seconds that an average can cover.
const CHOICES: [u64; 4] = [5, 10, 30, 60];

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

/// An app and where it downloads from.
pub(crate) type Place = (AppPath, Destination);

/// Measures how fast the apps download from each place, over all of their connections there.
#[derive(Default)]
pub(crate) struct Gauges(HashMap<Place, Gauge>);

/// Counts bytes.
#[derive(Default)]
struct Gauge {
    this_second: u64,
    /// The latest comes first.
    seconds_before: VecDeque<u64>,
}

impl Gauges {
    pub(crate) fn add(&mut self, place: &Place, bytes: u64) {
        let gauge = match self.0.get_mut(place) {
            Some(gauge) => gauge,
            None if bytes == 0 => return,
            None => self.0.entry(place.clone()).or_default(),
        };
        gauge.this_second += bytes;
    }

    /// The speed up to now.
    pub(crate) fn speed(&self, place: &Place) -> DownloadSpeed {
        let Some(Gauge { this_second, seconds_before }) = self.0.get(place) else { return DownloadSpeed::default() };
        let bytes = |seconds: u64| this_second + seconds_before.iter().take(seconds as usize - 1).sum::<u64>();
        DownloadSpeed(CHOICES.map(|seconds| bytes(seconds) / seconds))
    }

    /// Begins another second, and forgets the places without a download.
    pub(crate) fn turn(&mut self) {
        self.0.retain(|_, Gauge { this_second, seconds_before }| {
            seconds_before.push_front(mem::take(this_second));
            seconds_before.truncate(CHOICES[CHOICES.len() - 1] as usize);
            seconds_before.iter().any(|bytes| *bytes > 0)
        });
    }
}

/// Such as `4.8 Mbit/s`. None if it is nothing to speak of.
pub(crate) fn megabits(bytes_per_second: u64) -> Option<String> {
    let speed = bytes_per_second as f64 * 8.0 / 1e6;
    let digits = if speed < 1.0 { 2 } else { usize::from(speed < 100.0) };
    (speed >= 0.01).then(|| format!("{speed:.digits$} Mbit/s"))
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
