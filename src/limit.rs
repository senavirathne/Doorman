//! How much data a profile may use.

use std::fmt;
use std::str::FromStr;

use crate::{Invalid, ProfileName, size};

const UNITS: [(&str, f64); 4] = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("KB", 1e3)];

/// Such as of `1.5 GB`.
pub(crate) fn bytes_of(number: &str, unit: &str) -> Option<u64> {
    let (_, unit) = UNITS.iter().find(|(name, _)| *name == unit)?;
    let bytes = (number.parse::<f64>().ok()? * unit).round();
    (1.0..1e18).contains(&bytes).then_some(bytes as u64)
}

/// `bytes_of` reads it.
pub(crate) fn amount(bytes: u64) -> String {
    let bytes = bytes as f64;
    let (unit, size) = UNITS.iter().find(|(_, size)| bytes >= *size).unwrap_or(&UNITS[3]);
    format!("{} {unit}", bytes / size)
}

/// Such as `500 MB a day` or `1.5 GB a month`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub bytes: u64,
    pub period: Period,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Month,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitUse {
    /// In bytes, since the day or the month began.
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
    pub(crate) fn notice(&self, profile: &ProfileName) -> Option<(String, String)> {
        let (now, next) = self.limit.period.names();
        let (used, bytes) = (size(self.used), size(self.limit.bytes));
        match self.stage() {
            Stage::Below => None,
            Stage::Near => Some((
                format!("Doorman: The profile {profile} has used {used} of {bytes} {now}"),
                "At the limit, apps can’t connect to the internet any more.".to_string(),
            )),
            Stage::Reached => Some((
                format!("Doorman: The profile {profile} has reached its limit of {}", self.limit),
                format!(
                    "Apps can’t connect to the internet until {next}. To go on now, raise the limit or use another \
                     profile."
                ),
            )),
        }
    }
}

impl Period {
    /// The present one, and the next.
    pub(crate) fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Day => ("today", "tomorrow"),
            Self::Month => ("this month", "next month"),
        }
    }
}

impl FromStr for Limit {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let [number, unit, "a", period] = words[..] else { return Err(Invalid) };
        let period = match period {
            "day" => Period::Day,
            "month" => Period::Month,
            _ => return Err(Invalid),
        };
        Ok(Self { bytes: bytes_of(number, unit).ok_or(Invalid)?, period })
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let period = if self.period == Period::Day { "day" } else { "month" };
        write!(formatter, "{} a {period}", amount(self.bytes))
    }
}

impl FromStr for LimitUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (used, limit) = text.split_once(' ').ok_or(Invalid)?;
        Ok(Self { used: used.parse().map_err(|_| Invalid)?, limit: limit.parse()? })
    }
}

impl fmt::Display for LimitUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}", self.used, self.limit)
    }
}
