//! How fast apps may exchange data with a site. Streaming sites choose the video quality by the speed they get, so
//! a limit makes them use less data.

use std::fmt;
use std::str::FromStr;

use crate::{App, Destination, Invalid};

/// The hosts that the videos of some sites come from. Instagram's pictures come from the same ones.
pub(crate) const SITES: [(&str, &[&str]); 7] = [
    ("YouTube", &["*.googlevideo.com"]),
    ("Facebook", &["video*.fbcdn.net"]),
    ("Instagram", &["*.cdninstagram.com", "instagram*.fbcdn.net"]),
    ("TikTok", &["v*.tiktok.com"]),
    ("X", &["video.twimg.com"]),
    ("Netflix", &["*.nflxvideo.net"]),
    ("Twitch", &["*.ttvnw.net"]),
];

/// The hosts of a site such as YouTube.
pub(crate) fn hosts_of(site: &str) -> Option<&'static [&'static str]> {
    SITES.iter().find(|(name, _)| name.eq_ignore_ascii_case(site)).map(|(_, hosts)| *hosts)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        Ok(Self { app: app.trim().parse()?, destination: destination.parse()?, speed: speed.parse()? })
    }
}

impl fmt::Display for SpeedLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} to {}", self.app, self.destination, self.speed)
    }
}
