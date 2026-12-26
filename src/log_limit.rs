//! When old connections go from the log, so that it doesn't grow without end, unless someone wants that.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;
use std::{fmt, fs, io};

use crate::limit::{amount, bytes_of};
use crate::{Day, Invalid, Moment, activity, size};

const MINUTES_OF_DAY: u64 = 24 * 60;
const MINUTES_OF_YEAR: u64 = 365 * MINUTES_OF_DAY;
/// With more free space than this, a disk isn't almost full.
const LITTLE_SPACE: u64 = 5_000_000_000;
/// It takes some days to see how fast the log grows.
const DAYS_FOR_ESTIMATE: i64 = 3;

/// What someone chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepLog {
    /// Connections go after so many minutes.
    Time(u64),
    /// The oldest go once the log has more bytes.
    Size(u64),
    /// Nothing goes, and neither does the data use.
    Forever,
}

/// The limits in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogLimit {
    pub choice: KeepLog,
    /// None if connections stay however old they are.
    minutes: Option<u64>,
    /// None if the log can have any size.
    bytes: Option<u64>,
}

/// The bytes that the log has for each day, the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogSize(pub Vec<(Day, u64)>);

/// What people should know before Doorman deletes connections, or before the disk is full because it doesn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogNotice {
    /// The connections of this day are the next.
    Tomorrow(Day),
    AlmostFull {
        size: u64,
        limit: u64,
    },
    DiskAlmostFull {
        free: u64,
        size: u64,
    },
}

impl KeepLog {
    /// The largest that the window offers. Up to these, the other kind of limit is a safety net.
    const LONGEST: u64 = MINUTES_OF_YEAR;
    const LARGEST: u64 = 10_000_000_000;

    pub const fn days(days: u64) -> Self {
        Self::Time(days * MINUTES_OF_DAY)
    }
}

impl LogSize {
    /// Asks a running firewall.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<Self> {
        let answer = activity::ask(socket.as_ref(), "log-size")?;
        answer.parse().map_err(|_| io::Error::other("the firewall has sent something else"))
    }

    pub fn bytes(&self) -> u64 {
        self.0.iter().map(|(_, bytes)| bytes).sum()
    }

    pub fn first(&self) -> Option<Day> {
        self.0.first().map(|(day, _)| *day)
    }

    /// How many bytes come with each day, going by those before today.
    fn growth(&self, today: Day) -> Option<u64> {
        let earlier: Vec<_> = self.0.iter().filter(|(day, _)| (1..=30).contains(&days_between(*day, today))).collect();
        let days = days_between(earlier.first()?.0, today);
        (days >= DAYS_FOR_ESTIMATE).then(|| earlier.iter().map(|(_, bytes)| bytes).sum::<u64>() / days as u64)
    }
}

impl LogLimit {
    /// Takes the path of the rules.
    pub fn load(rules: &Path) -> Self {
        let text = fs::read_to_string(file(rules)).unwrap_or_default();
        Self::of(&text.lines().filter_map(|line| line.parse().ok()).collect::<Vec<_>>())
    }

    /// Given the text of the file. Unlike `load`, this doesn't pass over mistakes.
    pub(crate) fn load_from(text: &str) -> Result<Self, String> {
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        let read =
            |line: &str| line.trim().parse().map_err(|_| format!("“{line}” isn’t a time, a size or the word forever"));
        lines.map(read).collect::<Result<Vec<KeepLog>, _>>().map(|lines| Self::of(&lines))
    }

    fn of(lines: &[KeepLog]) -> Self {
        match lines[..] {
            // Up to version 0.7.2, both counted. They stay until someone chooses again.
            [choice @ KeepLog::Time(minutes), KeepLog::Size(bytes)] => {
                Self { choice, minutes: Some(minutes), bytes: Some(bytes) }
            }
            [choice, ..] => choice.into(),
            [] => Self::default(),
        }
    }

    pub fn change(rules: &Path, choice: KeepLog) -> io::Result<()> {
        fs::write(file(rules), format!("{choice}\n"))
    }

    /// Whether the data use of apps goes too, which stays for a year otherwise.
    pub(crate) fn is_forever(&self) -> bool {
        self.choice == KeepLog::Forever
    }

    /// The most bytes that the log may have.
    pub(crate) fn bytes(&self) -> Option<u64> {
        self.bytes
    }

    /// How long connections may stay.
    pub(crate) fn time(&self) -> Option<Duration> {
        self.minutes.map(|minutes| Duration::from_secs(minutes * 60))
    }

    /// Without the limit of time, as long as nobody has said that connections go.
    pub(crate) fn without_time(self) -> Self {
        Self { minutes: None, ..self }
    }

    /// Whether nothing of this day stays.
    pub(crate) fn is_too_old(&self, day: Day, now: Moment) -> bool {
        self.start(now).is_some_and(|start| seconds_at_start(day.next()) <= start)
    }

    /// Whether only a part of this day stays.
    pub(crate) fn starts_within(&self, day: Day, now: Moment) -> bool {
        !self.is_too_old(day, now) && self.start(now).is_some_and(|start| seconds_at_start(day) < start)
    }

    /// Whether what has ended then is too old, even with some seconds to spare. Both are as of `Moment::seconds`.
    pub(crate) fn is_over(&self, end: i64, spare: i64, now: Moment) -> bool {
        self.start(now).is_some_and(|start| end + spare < start)
    }

    /// So many seconds late, the lines of a part of a day can go.
    pub(crate) fn spare(&self) -> i64 {
        self.minutes.unwrap_or_default() as i64 * 60 / 24
    }

    /// What is older than this goes, in seconds as of `Moment::seconds`. Limits in days are for whole days, today included.
    fn start(&self, now: Moment) -> Option<i64> {
        let minutes = self.minutes?;
        Some(match self.whole_days() {
            Some(days) => seconds_at_start(now.day.next()) - days * MINUTES_OF_DAY as i64 * 60,
            None => now.seconds() - minutes as i64 * 60,
        })
    }

    /// None if the limit isn't one of whole days.
    fn whole_days(&self) -> Option<i64> {
        self.minutes
            .filter(|minutes| minutes.is_multiple_of(MINUTES_OF_DAY))
            .map(|minutes| (minutes / MINUTES_OF_DAY) as i64)
    }

    /// How many of the oldest days go now. The last one stays, because a part of it can be enough.
    pub(crate) fn surplus(&self, log: &LogSize, now: Moment) -> usize {
        let mut rest = log.bytes();
        let goes = |(index, (day, bytes)): &(usize, &(Day, u64))| {
            let is_too_much = index + 1 < log.0.len() && self.bytes.is_some_and(|limit| rest > limit);
            rest -= bytes;
            is_too_much || self.is_too_old(*day, now)
        };
        log.0.iter().enumerate().take_while(goes).count()
    }

    /// What people should know now, before something happens. Only a log that grows without end depends on the free space.
    pub fn notice(&self, log: &LogSize, today: Day, free: impl FnOnce() -> io::Result<u64>) -> Option<LogNotice> {
        let (first, size) = (log.first()?, log.bytes());
        if self.is_forever() {
            let free = free().ok().filter(|free| *free < LITTLE_SPACE);
            return free.map(|free| LogNotice::DiskAlmostFull { free, size });
        }
        let is_time = |days: i64| days > 1 && days_between(first, today) >= days - 1;
        if self.whole_days().is_some_and(is_time) {
            return Some(LogNotice::Tomorrow(first));
        }
        let limit = self.bytes.filter(|limit| size >= limit / 10 * 9)?;
        Some(LogNotice::AlmostFull { size, limit })
    }

    /// Such as `Connections are deleted after 30 days.`
    pub fn rule(&self) -> String {
        match self.choice {
            KeepLog::Time(_) => format!("Connections are deleted after {}.", self.choice),
            KeepLog::Size(_) => {
                format!("The oldest connections are deleted once the log is larger than {}.", self.choice)
            }
            KeepLog::Forever => {
                "Nothing is deleted. The log grows without end and can take a lot of disk space.".to_string()
            }
        }
    }

    /// The limit that nobody has chosen.
    pub fn safety_net(&self) -> Option<String> {
        match self.choice {
            KeepLog::Time(_) => self.bytes.map(|bytes| format!("The log never gets larger than {}.", amount(bytes))),
            KeepLog::Size(_) => {
                self.minutes.map(|minutes| format!("Nothing stays longer than {}.", KeepLog::Time(minutes)))
            }
            KeepLog::Forever => None,
        }
    }

    /// How large the log is, and what goes next and when.
    pub fn state(&self, log: &LogSize, now: Moment) -> String {
        let Some(first) = log.first() else { return "The log is empty.".to_string() };
        let fullness = match self.choice {
            KeepLog::Size(limit) => match log.bytes() as u128 * 100 / u128::from(limit) {
                0 => ", so it is less than 1% full".to_string(),
                percent => format!(", so it is {}% full", percent.min(100)),
            },
            _ => String::new(),
        };
        let state = format!("The log has {} now{fullness}.", size(log.bytes()));
        if self.minutes.is_some() && self.whole_days().is_none() {
            return state; // some of them go each minute
        }
        let end = self.end(log, first, now.day).map(|end| format!(" They are deleted {end}.")).unwrap_or_default();
        format!("{state} The oldest connections are from {}.{end}", first.brief(now.day))
    }

    /// When the connections of the first day go, such as `on 26 December` or `once it is full, probably around 14 January`.
    fn end(&self, log: &LogSize, first: Day, today: Day) -> Option<String> {
        let is_by_size = matches!(self.choice, KeepLog::Size(_));
        let days_by_time = self.whole_days().map(|days| days_between(today, first) + days);
        let left = self.bytes.map(|limit| limit.saturating_sub(log.bytes()));
        let growth = log.growth(today).filter(|growth| *growth > 0);
        let days_by_size = left.zip(growth).map(|(left, growth)| (left / growth) as i64);
        if let Some(days) = days_by_time.filter(|days| days_by_size.map_or(!is_by_size, |other| *days <= other)) {
            return today.in_days(days.max(1)).map(|day| day.with_on(today));
        }
        let limit = self.bytes?;
        let once = if is_by_size { "once it is full".to_string() } else { format!("once it has {}", amount(limit)) };
        let near = days_by_size.filter(|days| *days <= 365).and_then(|days| today.in_days(days));
        Some(match near {
            Some(day) if day <= today.next() => format!("{once}, probably {}", day.brief(today)),
            Some(day) => format!("{once}, probably around {}", day.brief(today)),
            None => once,
        })
    }

    /// What someone has to approve, such as `delete connections from its log after 7 days`. The size is unknown while the
    /// firewall is off.
    pub fn change_text(&self, log: Option<&LogSize>, now: Moment) -> String {
        let choice = self.choice;
        let is_large = "The log can take a lot of disk space then";
        let text = match choice {
            KeepLog::Time(minutes) if minutes <= KeepLog::LONGEST => {
                format!("delete connections from its log after {choice}")
            }
            KeepLog::Time(_) => format!("delete connections from its log only after {choice}. {is_large}"),
            KeepLog::Size(bytes) if bytes <= KeepLog::LARGEST => {
                format!("delete the oldest connections once its log is larger than {choice}")
            }
            KeepLog::Size(_) => {
                format!("delete the oldest connections only once its log is larger than {choice}. {is_large}")
            }
            KeepLog::Forever => {
                let size = log.map(|log| format!(". It has {} now", size(log.bytes()))).unwrap_or_default();
                return format!(
                    "keep all connections and the data use of all apps and sites forever. {}{size}",
                    "The log then grows without end and can take a lot of disk space"
                );
            }
        };
        match log.map(|log| self.deleted_at_once(log, now)) {
            None => format!("{text}. That can delete connections now"),
            Some(None) => text,
            Some(Some(days)) => format!("{text}. That deletes {days}"),
        }
    }

    /// Such as `those from 1 to 10 December now`.
    fn deleted_at_once(&self, log: &LogSize, now: Moment) -> Option<String> {
        let (gone, rest) = log.0.split_at(self.surplus(log, now));
        let is_cut = |(day, bytes): &&(Day, u64)| {
            self.starts_within(*day, now) || self.bytes.is_some_and(|limit| rest.len() == 1 && *bytes > limit)
        };
        let part = rest.first().filter(is_cut).map(|(day, _)| format!("a part of those from {}", day.brief(now.day)));
        let days = match gone {
            [] => return part.map(|part| format!("{part} now")),
            [(day, _)] => day.brief(now.day),
            [(first, _), .., (last, _)] => range(*first, *last, now.day),
        };
        Some(format!("those from {days} now{}", part.map(|part| format!(", and {part}")).unwrap_or_default()))
    }

    /// For the terminal. The size is unknown while the firewall is off.
    pub fn report(&self, log: Option<&LogSize>, now: Moment) -> String {
        let state = log.map_or_else(
            || "The firewall is off, so nobody can say how large the log is.".to_string(),
            |log| self.state(log, now),
        );
        [Some(self.rule()), Some(state), self.safety_net()].into_iter().flatten().map(|line| line + "\n").collect()
    }
}

impl LogNotice {
    pub fn title(&self) -> String {
        match self {
            Self::Tomorrow(_) => "Doorman deletes the oldest connections tomorrow",
            Self::AlmostFull { .. } => "The log of connections is almost full",
            Self::DiskAlmostFull { .. } => "The disk is almost full",
        }
        .to_string()
    }

    pub fn text(&self, now: Moment) -> String {
        match self {
            Self::Tomorrow(day) => {
                let day = day.brief(now.day);
                format!("They are from {day}. Click to keep them longer, or to save them first.")
            }
            Self::AlmostFull { size: bytes, limit } => format!(
                "It has {} of {}. Then Doorman deletes the oldest connections. Click to give it more space, or to save them first.",
                size(*bytes),
                size(*limit)
            ),
            Self::DiskAlmostFull { free, size: bytes } => format!(
                "It has only {} left. Doorman keeps every connection, which takes {} so far. Click to change that.",
                size(*free),
                size(*bytes)
            ),
        }
    }
}

/// As of `Moment::seconds`.
fn seconds_at_start(day: Day) -> i64 {
    day.number() * MINUTES_OF_DAY as i64 * 60
}

fn days_between(earlier: Day, later: Day) -> i64 {
    later.number() - earlier.number()
}

/// Such as `1 to 10 December`, or `30 November to 10 December`.
fn range(first: Day, last: Day, today: Day) -> String {
    let is_recent = last.next() >= today; // it is called yesterday then
    if !is_recent && (first.year, first.month) == (last.year, last.month) {
        format!("{} to {}", first.day, last.brief(today))
    } else {
        format!("{} to {}", first.brief(today), last.brief(today))
    }
}

fn file(rules: &Path) -> PathBuf {
    rules.with_extension("keep-log")
}

impl Default for KeepLog {
    fn default() -> Self {
        Self::days(30)
    }
}

impl Default for LogLimit {
    fn default() -> Self {
        KeepLog::default().into()
    }
}

/// The other kind of limit is a safety net, unless someone wants more than that.
impl From<KeepLog> for LogLimit {
    fn from(choice: KeepLog) -> Self {
        let (minutes, bytes) = match choice {
            KeepLog::Time(minutes) => (Some(minutes), (minutes <= KeepLog::LONGEST).then_some(KeepLog::LARGEST)),
            KeepLog::Size(bytes) => ((bytes <= KeepLog::LARGEST).then_some(KeepLog::LONGEST), Some(bytes)),
            KeepLog::Forever => (None, None),
        };
        Self { choice, minutes, bytes }
    }
}

impl FromStr for KeepLog {
    type Err = Invalid;

    /// Such as `60 days`, `2 GB` or `forever`.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        if text == "forever" {
            return Ok(Self::Forever);
        }
        let (number, unit) = text.split_once(' ').ok_or(Invalid)?;
        if let Some(bytes) = bytes_of(number, unit) {
            return Ok(Self::Size(bytes));
        }
        let number: f64 = number.parse().map_err(|_| Invalid)?;
        let in_days = |days: f64| (number * days).round().max(1.0) * MINUTES_OF_DAY as f64;
        let minutes = match unit.strip_suffix('s').unwrap_or(unit) {
            "min" | "minute" => number,
            "h" | "hour" => number * 60.0,
            "day" => number * MINUTES_OF_DAY as f64,
            "week" => in_days(7.0),
            "month" => in_days(365.0 / 12.0),
            "year" => in_days(365.0),
            _ => return Err(Invalid),
        };
        let is_amount = number > 0.0 && (0.5..1e15).contains(&minutes);
        if is_amount { Ok(Self::Time(minutes.round() as u64)) } else { Err(Invalid) }
    }
}

impl fmt::Display for KeepLog {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        const UNITS: [(u64, &str); 4] =
            [(MINUTES_OF_YEAR, "year"), (MINUTES_OF_DAY, "day"), (60, "hour"), (1, "minute")];
        match self {
            Self::Time(minutes) => {
                let (length, unit) =
                    UNITS.iter().find(|(length, _)| minutes.is_multiple_of(*length)).unwrap_or(&UNITS[3]);
                let count = minutes / length;
                write!(formatter, "{count} {unit}{}", if count == 1 { "" } else { "s" })
            }
            Self::Size(bytes) => formatter.write_str(&amount(*bytes)),
            Self::Forever => formatter.write_str("forever"),
        }
    }
}

/// A line for each day, such as `2026-12-22 1250000`.
impl FromStr for LogSize {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let read = |line: &str| {
            let (day, bytes) = line.split_once(' ').ok_or(Invalid)?;
            Ok((day.parse()?, bytes.parse().map_err(|_| Invalid)?))
        };
        text.lines().map(read).collect::<Result<_, _>>().map(Self)
    }
}

impl fmt::Display for LogSize {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.iter().try_for_each(|(day, bytes)| writeln!(formatter, "{day} {bytes}"))
    }
}

impl FromStr for LogNotice {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let number = |text: &str| text.parse().map_err(|_| Invalid);
        match text.split(' ').collect::<Vec<_>>()[..] {
            ["tomorrow", day] => Ok(Self::Tomorrow(day.parse()?)),
            ["almost-full", size, limit] => Ok(Self::AlmostFull { size: number(size)?, limit: number(limit)? }),
            ["disk-almost-full", free, size] => Ok(Self::DiskAlmostFull { free: number(free)?, size: number(size)? }),
            _ => Err(Invalid),
        }
    }
}

impl fmt::Display for LogNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Tomorrow(day) => write!(formatter, "tomorrow {day}"),
            Self::AlmostFull { size, limit } => write!(formatter, "almost-full {size} {limit}"),
            Self::DiskAlmostFull { free, size } => write!(formatter, "disk-almost-full {free} {size}"),
        }
    }
}
