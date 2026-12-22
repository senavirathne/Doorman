//! How much data each app sends and receives over the internet.

use std::collections::BTreeMap;
use std::fmt::{self, Write};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{AppPath, Invalid};

/// An app's data in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUse {
    pub app: AppPath,
    pub last_second: u64,
    pub today: u64,
    pub this_month: u64,
}

/// A day on this Mac's calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// Adds up what the firewall relays. A file for each day, such as `2026-12-22`, keeps the sums.
pub(crate) struct Meter {
    folder: PathBuf,
    day: Day,
    apps: BTreeMap<AppPath, Sums>,
}

#[derive(Default)]
struct Sums {
    /// What the app's connections have added since the last second.
    new: Arc<AtomicU64>,
    last_second: u64,
    today: u64,
    earlier_this_month: u64,
}

impl Meter {
    /// Goes on from the sums in the folder's files. It does without those that it can't read.
    pub(crate) fn new(folder: PathBuf, day: Day) -> Self {
        let mut meter = Self { folder, day, apps: BTreeMap::new() };
        for earlier in 1..=day.day {
            let text = fs::read_to_string(meter.folder.join(Day { day: earlier, ..day }.to_string()));
            for (bytes, app) in text.unwrap_or_default().lines().filter_map(|line| line.split_once(' ')) {
                let (Ok(bytes), Ok(app)) = (bytes.parse::<u64>(), app.parse()) else { continue };
                let sums = meter.apps.entry(app).or_default();
                *if earlier == day.day { &mut sums.today } else { &mut sums.earlier_this_month } += bytes;
            }
        }
        meter
    }

    /// The app's connections add their bytes to this.
    pub(crate) fn counter(&mut self, app: AppPath) -> Arc<AtomicU64> {
        self.apps.entry(app).or_default().new.clone()
    }

    /// Adds up the last second.
    pub(crate) fn tick(&mut self, day: Day) -> io::Result<()> {
        let is_new_day = day != self.day;
        let saved = if is_new_day { self.save() } else { Ok(()) };
        if is_new_day {
            let open = std::mem::replace(self, Self::new(self.folder.clone(), day)).apps;
            for (app, sums) in open {
                self.apps.entry(app).or_default().new = sums.new;
            }
        }
        for sums in self.apps.values_mut() {
            sums.last_second = sums.new.swap(0, Ordering::Relaxed);
            sums.today += sums.last_second;
        }
        saved
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        let mut text = String::new();
        for (app, sums) in self.apps.iter().filter(|(_, sums)| sums.today > 0) {
            writeln!(text, "{} {app}", sums.today).expect("a string takes any text");
        }
        if text.is_empty() {
            return Ok(());
        }
        let file = self.folder.join(self.day.to_string());
        let new = file.with_extension("new");
        fs::create_dir_all(&self.folder)?;
        fs::write(&new, text)?;
        fs::rename(new, file)
    }

    /// The apps that have used data this month.
    pub(crate) fn list(&self) -> Vec<DataUse> {
        let data = self.apps.iter().map(|(app, sums)| DataUse {
            app: app.clone(),
            last_second: sums.last_second,
            today: sums.today,
            this_month: sums.earlier_this_month + sums.today,
        });
        data.filter(|data| data.this_month > 0).collect()
    }
}

/// A number of bytes, as the Finder writes it.
pub fn size(bytes: u64) -> String {
    const UNITS: [(f64, &str, usize); 4] = [(1e3, "KB", 0), (1e6, "MB", 1), (1e9, "GB", 2), (1e12, "TB", 2)];
    if bytes < 1_000 {
        return format!("{bytes} B");
    }
    let bytes = bytes as f64;
    let fits = |(unit, _, digits): &&(f64, &str, usize)| {
        let step = 10_f64.powi(*digits as i32);
        (bytes / unit * step).round() / step < 1_000.0
    };
    let (unit, name, digits) = UNITS.iter().find(fits).unwrap_or(&UNITS[3]);
    format!("{:.digits$} {name}", bytes / unit)
}

impl FromStr for DataUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.splitn(4, ' ');
        let mut number = || parts.next().and_then(|number| number.parse().ok()).ok_or(Invalid);
        let (last_second, today, this_month) = (number()?, number()?, number()?);
        Ok(Self { app: parts.next().ok_or(Invalid)?.parse()?, last_second, today, this_month })
    }
}

impl fmt::Display for DataUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} {} {}", self.last_second, self.today, self.this_month, self.app)
    }
}

impl FromStr for Day {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.splitn(3, '-').map(|part| part.parse::<u16>().map_err(|_| Invalid));
        let mut part = || parts.next().ok_or(Invalid)?;
        let (year, month, day) = (part()?, part()?, part()?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err(Invalid);
        }
        Ok(Self { year, month: month as u8, day: day as u8 })
    }
}

impl fmt::Display for Day {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}
