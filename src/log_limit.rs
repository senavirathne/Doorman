//! How much of the log of connections stays, so that it doesn't grow without end.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fmt, fs, io};

use crate::limit::{amount, bytes_of};
use crate::{Invalid, activity};

/// The oldest connections go once either is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogLimit {
    pub days: u16,
    pub bytes: u64,
}

/// One of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepLog {
    Days(u16),
    Bytes(u64),
}

impl LogLimit {
    /// The longest that Doorman keeps connections.
    pub const DAYS: u16 = 30;

    /// Takes the path of the rules. What is missing, or a mistake, is as it was at first.
    pub fn load(rules: &Path) -> Self {
        let text = fs::read_to_string(file(rules)).unwrap_or_default();
        text.lines().filter_map(|line| line.parse().ok()).fold(Self::default(), Self::with)
    }

    pub fn change(rules: &Path, change: KeepLog) -> io::Result<()> {
        fs::write(file(rules), Self::load(rules).with(change).to_string())
    }

    /// Asks a running firewall how many bytes the log has now.
    pub fn used(socket: impl AsRef<Path>) -> io::Result<u64> {
        let bytes = activity::ask(socket.as_ref(), "log-size")?;
        bytes.trim().parse().map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn with(self, change: KeepLog) -> Self {
        match change {
            KeepLog::Days(days) => Self { days, ..self },
            KeepLog::Bytes(bytes) => Self { bytes, ..self },
        }
    }
}

impl Default for LogLimit {
    fn default() -> Self {
        Self { days: Self::DAYS, bytes: 100_000_000 }
    }
}

fn file(rules: &Path) -> PathBuf {
    rules.with_extension("keep-log")
}

impl fmt::Display for LogLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        writeln!(formatter, "{}\n{}", KeepLog::Days(self.days), KeepLog::Bytes(self.bytes))
    }
}

impl FromStr for KeepLog {
    type Err = Invalid;

    /// Such as `14 days` or `100 MB`.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (number, unit) = text.split_once(' ').ok_or(Invalid)?;
        if matches!(unit, "day" | "days") {
            let days = number.parse().map_err(|_| Invalid)?;
            return if (1..=LogLimit::DAYS).contains(&days) { Ok(Self::Days(days)) } else { Err(Invalid) };
        }
        let bytes = bytes_of(number, unit).ok_or(Invalid)?;
        if (1_000_000..=10_000_000_000).contains(&bytes) { Ok(Self::Bytes(bytes)) } else { Err(Invalid) }
    }
}

impl fmt::Display for KeepLog {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Days(1) => formatter.write_str("1 day"),
            Self::Days(days) => write!(formatter, "{days} days"),
            Self::Bytes(bytes) => formatter.write_str(&amount(*bytes)),
        }
    }
}
