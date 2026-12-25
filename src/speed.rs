//! How fast apps may exchange data with a site.

use std::fmt;
use std::str::FromStr;

use crate::{App, Destination, Invalid};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Speed(u64);

/// Such as `* *.googlevideo.com to 1.1 Mbit/s`. All connections that it covers share the speed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeedLimit {
    pub app: App,
    pub destination: Destination,
    pub speed: Speed,
}

impl Speed {
    pub fn bits_per_second(self) -> u64 {
        self.0
    }
}

impl FromStr for Speed {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (number, bits) = match (text.strip_suffix(" Mbit/s"), text.strip_suffix(" MB/s")) {
            (Some(number), _) => (number, 1.0),
            (_, Some(number)) => (number, 8.0),
            _ => return Err(Invalid),
        };
        let megabits = number.parse::<f64>().map_err(|_| Invalid)? * bits;
        let is_sensible = (0.01..=100_000.0).contains(&megabits);
        if is_sensible { Ok(Self((megabits * 1e6).round() as u64)) } else { Err(Invalid) }
    }
}

impl fmt::Display for Speed {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} Mbit/s", self.0 as f64 / 1e6)
    }
}

impl FromStr for SpeedLimit {
    type Err = Invalid;

    /// An app's path may hold spaces.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (place, speed) = text.trim().rsplit_once(" to ").ok_or(Invalid)?;
        let (app, destination) = place.rsplit_once(char::is_whitespace).ok_or(Invalid)?;
        Ok(Self {
            app: app.trim().parse()?,
            destination: destination.parse::<Destination>()?.but_calls()?,
            speed: speed.parse()?,
        })
    }
}

impl fmt::Display for SpeedLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} to {}", self.app, self.destination, self.speed)
    }
}
