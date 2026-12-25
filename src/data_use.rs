//! How much data each app sends and receives over the internet.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    App, AppPath, Day, Days, Destination, Host, Invalid, Limit, LogLimit, Moment, Part, Period, ProfileName, Rules,
    activity, records,
};

/// A year, and the rest of the month in which it began.
const DAYS_KEPT: i64 = 366;
/// Of `2026-12-23 14:05:00`.
const START_LENGTH: usize = 19;
/// Videos come in bursts, so a few seconds say little.
const SPEED_SECONDS: usize = 10;
/// Of each app, in each way to sort them.
const PLACES_TOLD: usize = 20;

/// An app's data in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUse {
    pub app: AppPath,
    /// In a second, on average over the last ten.
    pub speed: u64,
    /// Since `Activity::session`.
    pub this_session: u64,
    pub today: u64,
    pub this_month: u64,
}

/// What uses UDP has no host to show.
pub(crate) const CALLS: &str = "Calls, games etc.";

/// What an app exchanges with one host. None stands for all that uses UDP, such as calls and games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceUse {
    pub host: Option<Host>,
    pub data: DataUse,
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

/// Adds up what apps send and receive, for each app, each host and each profile.
pub(crate) struct Meter {
    counters: BTreeMap<Place, Counter>,
    apps: DailySums<AppPath>,
    places: DailySums<Place>,
    profiles: Limited<ProfileName>,
    /// Those that have a limit of their own.
    parts: Limited<PartOfProfile>,
}

/// Where an app connects to. A line has the host first, such as `www.example.com /Applications/Safari.app`, or a dash.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    app: AppPath,
    /// As in `PlaceUse`.
    host: Option<Host>,
}

#[derive(Default)]
struct Counter {
    /// What the app's connections to the host have added since the last second.
    new: Arc<AtomicU64>,
    /// The latest comes first.
    seconds_before: [u64; SPEED_SECONDS],
    this_session: u64,
}

impl Counter {
    fn speed(&self) -> u64 {
        self.seconds_before.iter().sum::<u64>() / SPEED_SECONDS as u64
    }
}

impl Meter {
    /// Goes on from the sums in the folder.
    pub(crate) fn new(folder: PathBuf, day: Day) -> Self {
        let profiles = Limited::new(folder.join("profiles"), folder.join("since-limits"), day);
        // These have the names from when only sites could have a limit of their own.
        let parts = Limited::new(folder.join("limited-sites"), folder.join("since-site-limits"), day);
        let (places, apps) = (DailySums::new(folder.join("places"), day), DailySums::new(folder, day));
        Self { counters: BTreeMap::new(), apps, places, profiles, parts }
    }

    /// What the app exchanges with the host adds its bytes to this.
    pub(crate) fn counter(&mut self, app: AppPath, host: Option<Host>) -> Arc<AtomicU64> {
        self.counters.entry(Place { app, host }).or_default().new.clone()
    }

    /// The limits of a profile can count from a moment on. Another one starts again.
    pub(crate) fn follow_limits(&mut self, profile: &ProfileName, rules: &Rules) {
        self.profiles.since_start.follow(profile, rules.limit());
        let parts: Vec<(PartOfProfile, Limit)> = rules
            .limits()
            .filter(|(part, _)| !part.is_everything())
            .map(|(part, limit)| (PartOfProfile { part: part.clone(), profile: profile.clone() }, *limit))
            .collect();
        let is_gone = |part: &PartOfProfile| part.profile == *profile && !parts.iter().any(|(other, _)| other == part);
        self.parts.since_start.counts.retain(|part, _| !is_gone(part));
        parts.iter().for_each(|(part, limit)| self.parts.since_start.follow(part, Some(*limit)));
        self.parts.present = parts.into_iter().map(|(part, _)| part).collect();
    }

    /// Adds up the last second. The data counts for the profile in use.
    pub(crate) fn tick(&mut self, day: Day, profile: &ProfileName) -> io::Result<()> {
        self.profiles.present = vec![profile.clone()];
        let saved = self.apps.turn_to(day).and(self.places.turn_to(day));
        let saved = saved.and(self.profiles.days.turn_to(day)).and(self.parts.days.turn_to(day));
        for (place, counter) in &mut self.counters {
            let bytes = counter.new.swap(0, Ordering::Relaxed);
            counter.seconds_before.rotate_right(1);
            counter.seconds_before[0] = bytes;
            counter.this_session += bytes;
            self.apps.add(&place.app, bytes);
            self.places.add(place, bytes);
            self.profiles.add(bytes, |_| true);
            self.parts.add(bytes, |PartOfProfile { part, .. }| part.covers(&place.app, place.host.as_ref()));
        }
        saved
    }

    pub(crate) fn begin_session(&mut self) {
        self.counters.retain(|_, counter| Arc::strong_count(&counter.new) > 1); // the others have no open connection
        self.counters.values_mut().for_each(|counter| counter.this_session = 0);
    }

    /// Everything counts from zero, also for the limits.
    pub(crate) fn forget(&mut self) -> io::Result<()> {
        self.begin_session();
        self.apps.forget().and(self.places.forget()).and(self.profiles.forget()).and(self.parts.forget())
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        self.apps.save().and(self.places.save()).and(self.profiles.save()).and(self.parts.save())
    }

    /// Everything goes after a year, unless someone wants to keep all of it. The hosts are in the log of connections too,
    /// so they stay no longer than its limit of time.
    pub(crate) fn forget_old(&self, limit: &LogLimit, now: Moment) -> io::Result<()> {
        let is_old = |day: Day| now.day.number() - day.number() >= DAYS_KEPT;
        let is_old_place = |day: Day| limit.is_too_old(day, now);
        let apps = if limit.is_forever() { Ok(()) } else { records::forget_if(&self.apps.folder, is_old) };
        apps.and(records::forget_if(&self.places.folder, is_old_place))
            .and(records::forget_if(&self.profiles.days.folder, is_old))
            .and(records::forget_if(&self.parts.days.folder, is_old))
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
        let new = |app: &AppPath, sum: Sum| {
            let data =
                DataUse { app: app.clone(), speed: 0, this_session: 0, today: sum.today, this_month: sum.this_month() };
            (app.clone(), data)
        };
        let mut apps: BTreeMap<AppPath, DataUse> = self.apps.sums.iter().map(|(app, sum)| new(app, *sum)).collect();
        for (Place { app, .. }, counter) in self.counters.iter().filter(|(_, counter)| counter.this_session > 0) {
            let data = apps.entry(app.clone()).or_insert_with(|| new(app, Sum::default()).1);
            data.speed += counter.speed();
            data.this_session += counter.this_session;
        }
        apps.into_values().collect()
    }

    /// Of each app, the hosts that it uses the most, now and in each of the times.
    pub(crate) fn places(&self) -> Vec<PlaceUse> {
        let mut apps = BTreeMap::<&AppPath, Vec<PlaceUse>>::new();
        let in_session = self.counters.iter().filter(|(_, counter)| counter.this_session > 0).map(|(place, _)| place);
        for place in self.places.sums.keys().chain(in_session).collect::<BTreeSet<_>>() {
            let sum = self.places.sums.get(place).copied().unwrap_or_default();
            let (speed, this_session) =
                self.counters.get(place).map_or((0, 0), |counter| (counter.speed(), counter.this_session));
            let (today, this_month) = (sum.today, sum.this_month());
            let data = DataUse { app: place.app.clone(), speed, this_session, today, this_month };
            apps.entry(&place.app).or_default().push(PlaceUse { host: place.host.clone(), data });
        }
        apps.into_values().flat_map(most_used).collect()
    }

    /// What counts for a limit of the profile.
    pub(crate) fn used_by(&self, profile: &ProfileName, part: &Part, limit: &Limit) -> u64 {
        if part.is_everything() {
            self.profiles.used(profile, limit)
        } else {
            self.parts.used(&PartOfProfile { part: part.clone(), profile: profile.clone() }, limit)
        }
    }
}

/// An app or a site with a limit of its own. A line has the site first, such as `site:youtube.com Travel light`. If there
/// is an app, it follows, with a tab after it. Its path can hold spaces, and so can the name of the profile.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PartOfProfile {
    part: Part,
    profile: ProfileName,
}

/// The sums of what can have a limit.
struct Limited<Name> {
    days: DailySums<Name>,
    since_start: SinceStart<Name>,
    /// Those that count now.
    present: Vec<Name>,
}

impl<Name: Clone + Ord + fmt::Display + FromStr> Limited<Name> {
    fn new(days: PathBuf, since_start: PathBuf, day: Day) -> Self {
        let days = DailySums::new(days, day);
        Self { days, since_start: SinceStart::new(since_start), present: Vec::new() }
    }

    fn add(&mut self, bytes: u64, is_included: impl Fn(&Name) -> bool) {
        for name in self.present.iter().filter(|name| is_included(name)) {
            self.days.add(name, bytes);
            self.since_start.add(name, bytes);
        }
    }

    fn used(&self, name: &Name, limit: &Limit) -> u64 {
        let sum = self.days.sums.get(name).copied().unwrap_or_default();
        match limit.start(self.days.day) {
            Some(start) => self.since_start.get(name, start),
            None if limit.period == Period::Day => sum.today,
            None => sum.this_month(),
        }
    }

    fn forget(&mut self) -> io::Result<()> {
        self.since_start.counts.values_mut().for_each(|(_, bytes)| *bytes = 0);
        self.days.forget()
    }

    fn save(&self) -> io::Result<()> {
        self.days.save().and(self.since_start.save())
    }
}

/// Those that are among the first in one way or another.
fn most_used(mut places: Vec<PlaceUse>) -> Vec<PlaceUse> {
    let ways: [fn(&DataUse) -> u64; 4] =
        [|data| data.speed, |data| data.this_session, |data| data.today, |data| data.this_month];
    let mut first = BTreeSet::new();
    for way in ways {
        places.sort_by_key(|place| Reverse(way(&place.data)));
        let used = places.iter().take(PLACES_TOLD).filter(|place| way(&place.data) > 0);
        first.extend(used.map(|place| place.host.clone()));
    }
    places.retain(|place| first.contains(&place.host));
    places
}

/// What was used since the start of a limit. A file has a line for each, such as `242100000 2026-12-23 14:05:00 Travel`.
struct SinceStart<Name> {
    file: PathBuf,
    counts: BTreeMap<Name, (Moment, u64)>,
}

impl<Name: Clone + Ord + fmt::Display + FromStr> SinceStart<Name> {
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
    fn follow(&mut self, name: &Name, limit: Option<Limit>) {
        match limit.and_then(|limit| limit.from) {
            Some(start) if self.counts.get(name).is_none_or(|(other, _)| *other != start) => {
                self.counts.insert(name.clone(), (start, 0));
            }
            Some(_) => {}
            None => drop(self.counts.remove(name)),
        }
    }

    fn add(&mut self, name: &Name, bytes: u64) {
        if let Some((_, sum)) = self.counts.get_mut(name) {
            *sum += bytes;
        }
    }

    fn get(&self, name: &Name, start: Moment) -> u64 {
        self.counts.get(name).filter(|(other, _)| *other == start).map_or(0, |(_, bytes)| *bytes)
    }

    fn save(&self) -> io::Result<()> {
        if self.counts.is_empty() && !self.file.exists() {
            return Ok(());
        }
        let line = |(name, (start, bytes)): (&Name, &(Moment, u64))| format!("{bytes} {start} {name}\n");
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

    fn forget(&mut self) -> io::Result<()> {
        self.sums.clear();
        records::forget(&self.folder)
    }

    fn save(&self) -> io::Result<()> {
        let (text, file) = (self.today(), self.folder.join(self.day.to_string()));
        if fs::read_to_string(&file).unwrap_or_default() == text {
            return Ok(()); // while nothing uses the network
        }
        let new = file.with_extension("new");
        fs::create_dir_all(&self.folder)?;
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
        let mut files = records::within(&self.folder, &Days::Last(days.into()).range(self.day));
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
        let (speed, this_session, today, this_month) = (number()?, number()?, number()?, number()?);
        Ok(Self { app: parts.next().ok_or(Invalid)?.parse()?, speed, this_session, today, this_month })
    }
}

impl fmt::Display for DataUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { app, speed, this_session, today, this_month } = self;
        write!(formatter, "{speed} {this_session} {today} {this_month} {app}")
    }
}

/// Such as `www.example.com`, or a dash for None.
fn read_host(text: &str) -> Result<Option<Host>, Invalid> {
    if text == "-" { Ok(None) } else { Ok(Some(text.parse::<Destination>()?.host)) }
}

fn write_host(host: Option<&Host>) -> String {
    host.map_or("-".to_string(), Host::to_string)
}

impl FromStr for PlaceUse {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (host, data) = text.split_once(' ').ok_or(Invalid)?;
        Ok(Self { host: read_host(host)?, data: data.parse()? })
    }
}

impl fmt::Display for PlaceUse {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}", write_host(self.host.as_ref()), self.data)
    }
}

impl FromStr for Place {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (host, app) = text.split_once(' ').ok_or(Invalid)?;
        Ok(Self { app: app.parse()?, host: read_host(host)? })
    }
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}", write_host(self.host.as_ref()), self.app)
    }
}

impl FromStr for PartOfProfile {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (site, rest) = text.split_once(' ').ok_or(Invalid)?;
        let (app, profile) = match rest.split_once('\t') {
            Some((app, profile)) => (app.parse()?, profile),
            None => (App::Any, rest),
        };
        let part = Part { app, site: site.parse::<Destination>()?.host };
        Ok(Self { part, profile: profile.parse()? })
    }
}

impl fmt::Display for PartOfProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { part: Part { app, site }, profile } = self;
        match app {
            App::Any => write!(formatter, "{site} {profile}"),
            app => write!(formatter, "{site} {app}\t{profile}"),
        }
    }
}
