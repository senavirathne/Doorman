//! How much data each app sends and receives over the internet.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{AppPath, Day, Invalid, Limit, Moment, Period, ProfileName, activity, records};

/// A year, and the rest of the month in which it began.
const DAYS_KEPT: u16 = 366;
/// Of `2026-12-23 14:05:00`.
const START_LENGTH: usize = 19;

/// An app's data in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUse {
    pub app: AppPath,
    pub last_second: u64,
    /// Since `Activity::session`.
    pub this_session: u64,
    pub today: u64,
    pub this_month: u64,
}

/// An app's data on one day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayUse {
    pub day: Day,
    pub bytes: u64,
    pub app: AppPath,
}

impl DayUse {
    /// Asks a running firewall for the last days, today included.
    pub fn read(socket: impl AsRef<Path>, days: u16) -> io::Result<Vec<Self>> {
        let history = activity::ask(socket.as_ref(), &format!("data {days}"))?;
        Ok(history.lines().filter_map(|line| line.parse().ok()).collect())
    }
}

/// Adds up what the firewall relays, for each app and for each profile.
pub(crate) struct Meter {
    counters: BTreeMap<AppPath, Counter>,
    apps: DailySums<AppPath>,
    profiles: DailySums<ProfileName>,
    since_start: SinceStart,
}

#[derive(Default)]
struct Counter {
    /// What the app's connections have added since the last second.
    new: Arc<AtomicU64>,
    last_second: u64,
    this_session: u64,
}

impl Meter {
    /// Goes on from the sums in the folder.
    pub(crate) fn new(folder: PathBuf, day: Day) -> Self {
        let profiles = DailySums::new(folder.join("profiles"), day);
        let since_start = SinceStart::new(folder.join("since-limits"));
        Self { counters: BTreeMap::new(), apps: DailySums::new(folder, day), profiles, since_start }
    }

    /// The app's connections add their bytes to this.
    pub(crate) fn counter(&mut self, app: AppPath) -> Arc<AtomicU64> {
        self.counters.entry(app).or_default().new.clone()
    }

    /// Adds up the last second. The data counts for the profile in use, which can have a limit.
    pub(crate) fn tick(&mut self, day: Day, profile: &ProfileName, limit: Option<Limit>) -> io::Result<()> {
        let saved = self.apps.turn_to(day).and(self.profiles.turn_to(day));
        self.since_start.follow(profile, limit);
        for (app, counter) in &mut self.counters {
            counter.last_second = counter.new.swap(0, Ordering::Relaxed);
            counter.this_session += counter.last_second;
            self.apps.add(app, counter.last_second);
            self.profiles.add(profile, counter.last_second);
            self.since_start.add(profile, counter.last_second);
        }
        saved
    }

    pub(crate) fn begin_session(&mut self) {
        self.counters.values_mut().for_each(|counter| counter.this_session = 0);
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        self.apps.save().and(self.profiles.save()).and(self.since_start.save())
    }

    /// What today's file for the apps holds once it is saved.
    pub(crate) fn today(&self) -> String {
        self.apps.today()
    }

    /// The files for the apps from the days before today.
    pub(crate) fn earlier_files(&self, days: u16) -> Vec<(Day, PathBuf)> {
        self.apps.earlier_files(days)
    }

    /// The apps that have used data this month, or in a session that began before it.
    pub(crate) fn list(&self) -> Vec<DataUse> {
        let in_session = self.counters.iter().filter(|(_, counter)| counter.this_session > 0).map(|(app, _)| app);
        let apps: BTreeSet<&AppPath> = self.apps.sums.keys().chain(in_session).collect();
        let data = apps.into_iter().map(|app| {
            let (sum, counter) = (self.apps.sums.get(app).copied().unwrap_or_default(), self.counters.get(app));
            DataUse {
                app: app.clone(),
                last_second: counter.map_or(0, |counter| counter.last_second),
                this_session: counter.map_or(0, |counter| counter.this_session),
                today: sum.today,
                this_month: sum.this_month(),
            }
        });
        data.collect()
    }

    /// What counts for the profile's limit.
    pub(crate) fn used_by(&self, profile: &ProfileName, limit: &Limit) -> u64 {
        let sum = self.profiles.sums.get(profile).copied().unwrap_or_default();
        match limit.start(self.profiles.day) {
            Some(start) => self.since_start.get(profile, start),
            None if limit.period == Period::Day => sum.today,
            None => sum.this_month(),
        }
    }
}

/// What profiles have used since the start of their limits. A file has a line for each, such as
/// `242100000 2026-12-23 14:05:00 Travel`.
struct SinceStart {
    file: PathBuf,
    counts: BTreeMap<ProfileName, (Moment, u64)>,
}

impl SinceStart {
    fn new(file: PathBuf) -> Self {
        let count = |line: &str| {
            let (bytes, rest) = line.split_once(' ')?;
            let (start, name) = rest.split_at_checked(START_LENGTH)?;
            Some((name.trim_start().parse().ok()?, (start.parse().ok()?, bytes.parse().ok()?)))
        };
        let counts = fs::read_to_string(&file).unwrap_or_default().lines().filter_map(count).collect();
        Self { file, counts }
    }

    /// Another limit starts again.
    fn follow(&mut self, profile: &ProfileName, limit: Option<Limit>) {
        match limit.and_then(|limit| limit.from) {
            Some(start) if self.counts.get(profile).is_none_or(|(other, _)| *other != start) => {
                self.counts.insert(profile.clone(), (start, 0));
            }
            Some(_) => {}
            None => drop(self.counts.remove(profile)),
        }
    }

    fn add(&mut self, profile: &ProfileName, bytes: u64) {
        if let Some((_, sum)) = self.counts.get_mut(profile) {
            *sum += bytes;
        }
    }

    fn get(&self, profile: &ProfileName, start: Moment) -> u64 {
        self.counts.get(profile).filter(|(other, _)| *other == start).map_or(0, |(_, bytes)| *bytes)
    }

    fn save(&self) -> io::Result<()> {
        if self.counts.is_empty() && !self.file.exists() {
            return Ok(());
        }
        let line = |(name, (start, bytes)): (&ProfileName, &(Moment, u64))| format!("{bytes} {start} {name}\n");
        let new = self.file.with_extension("new");
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&new, self.counts.iter().map(line).collect::<String>())?;
        fs::rename(new, &self.file)
    }
}

/// Bytes for each name. A file for each day, such as `2026-12-22`, keeps them.
struct DailySums<Name> {
    folder: PathBuf,
    day: Day,
    sums: BTreeMap<Name, Sum>,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    today: u64,
    earlier_this_month: u64,
}

impl Sum {
    fn this_month(self) -> u64 {
        self.earlier_this_month + self.today
    }
}

impl<Name: Clone + Ord + fmt::Display + FromStr> DailySums<Name> {
    /// Goes on from the sums in the folder's files. It does without those that it can't read.
    fn new(folder: PathBuf, day: Day) -> Self {
        let mut sums = BTreeMap::<Name, Sum>::new();
        for earlier in 1..=day.day {
            let text = fs::read_to_string(folder.join(Day { day: earlier, ..day }.to_string()));
            for (bytes, name) in text.unwrap_or_default().lines().filter_map(|line| line.split_once(' ')) {
                let (Ok(bytes), Ok(name)) = (bytes.parse::<u64>(), name.parse()) else { continue };
                let sum = sums.entry(name).or_default();
                *if earlier == day.day { &mut sum.today } else { &mut sum.earlier_this_month } += bytes;
            }
        }
        Self { folder, day, sums }
    }

    fn add(&mut self, name: &Name, bytes: u64) {
        if bytes > 0 {
            self.sums.entry(name.clone()).or_default().today += bytes;
        }
    }

    /// Starts the sums again if that is another day.
    fn turn_to(&mut self, day: Day) -> io::Result<()> {
        if day == self.day {
            return Ok(());
        }
        let saved = self.save();
        *self = Self::new(self.folder.clone(), day);
        saved
    }

    fn save(&self) -> io::Result<()> {
        let text = self.today();
        if text.is_empty() {
            return Ok(());
        }
        let file = self.folder.join(self.day.to_string());
        let new = file.with_extension("new");
        if !file.exists() {
            records::tidy(&self.folder, self.day, DAYS_KEPT)?;
        }
        fs::write(&new, text)?;
        fs::rename(new, file)
    }

    fn today(&self) -> String {
        let mut text = String::new();
        for (name, sum) in self.sums.iter().filter(|(_, sum)| sum.today > 0) {
            writeln!(text, "{} {name}", sum.today).expect("a string takes any text");
        }
        text
    }

    fn earlier_files(&self, days: u16) -> Vec<(Day, PathBuf)> {
        let mut files = records::recent(&self.folder, self.day, days);
        files.retain(|(day, _)| *day != self.day);
        files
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

impl FromStr for DayUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.splitn(3, ' ');
        let mut part = || parts.next().ok_or(Invalid);
        let (day, bytes, app) = (part()?, part()?, part()?);
        Ok(Self { day: day.parse()?, bytes: bytes.parse().map_err(|_| Invalid)?, app: app.parse()? })
    }
}

impl fmt::Display for DayUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} {}", self.day, self.bytes, self.app)
    }
}

impl FromStr for DataUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.splitn(5, ' ');
        let mut number = || parts.next().and_then(|number| number.parse().ok()).ok_or(Invalid);
        let (last_second, this_session, today, this_month) = (number()?, number()?, number()?, number()?);
        Ok(Self { app: parts.next().ok_or(Invalid)?.parse()?, last_second, this_session, today, this_month })
    }
}

impl fmt::Display for DataUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { app, last_second, this_session, today, this_month } = self;
        write!(formatter, "{last_second} {this_session} {today} {this_month} {app}")
    }
}
