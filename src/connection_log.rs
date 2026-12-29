//! The log of all connections. A file for each day keeps them, one on each line.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::mem;
use std::net::SocketAddr;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::app_path::file_name;
use crate::download_speed::Gauges;
use crate::pause::too_fast;
use crate::{
    Action, AppPath, Connection, Day, Days, Destination, Downloaded, Hostname, Invalid, LocalStream, LogLimit, LogSize,
    Moment, Pause, ProxyName, Rule, Rules, Signer, activity, records,
};

/// How a line says that it is about a call.
const CALL: &str = "call";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedConnection {
    pub start: Moment,
    /// How long it has been open, up to now or its end.
    pub seconds: u64,
    pub is_open: bool,
    pub action: Action,
    /// The program itself, which can be a helper inside an app.
    pub program: AppPath,
    /// The programs and scripts that led to it, the nearest first. Empty if macOS started it.
    pub started_by: String,
    /// None in the logs of versions that didn't look.
    pub signer: Option<Signer>,
    pub host: Option<Hostname>,
    pub address: SocketAddr,
    /// Whether it carries a call, or a game or something else over UDP. The log has only those that had to stop, and calls
    /// over TCP.
    pub is_call: bool,
    /// The path of the first page, in plain HTTP.
    pub path: Option<String>,
    pub sent: u64,
    pub received: u64,
    /// The blocklist that is the reason for blocking it.
    pub list: Option<String>,
    /// The bytes that the program downloads from there in a second right now, over all its connections to it. It is zero
    /// once the connection has ended.
    pub speed: u64,
    /// In how many seconds the program downloaded from there. If several connections did so at the same time, one of them
    /// has counted it. None in the logs of versions that didn't count.
    pub download_seconds: Option<u64>,
    /// The one that it went through, if any.
    pub proxy: Option<ProxyName>,
    /// The most bytes that the program downloaded from there in one of these seconds, over all its connections to it. Zero
    /// without a download, and in the logs of versions that didn't note it.
    pub max_speed: u64,
}

/// The log of some days, one connection after the other, so that a long one needs little memory. The open ones come last.
pub struct Log(io::Lines<BufReader<LocalStream>>);

impl Log {
    /// Asks a running firewall.
    pub fn read(socket: impl AsRef<Path>, days: Days) -> io::Result<Self> {
        let answer = activity::ask_for_stream(socket.as_ref(), &format!("log {days}"))?;
        Ok(Self(BufReader::with_capacity(1 << 16, answer).lines()))
    }
}

/// Leaves out the lines that it can't read, and ends early if the firewall does.
impl Iterator for Log {
    type Item = LoggedConnection;

    fn next(&mut self) -> Option<LoggedConnection> {
        self.0.by_ref().map_while(Result::ok).find_map(|line| line.parse().ok())
    }
}

impl LoggedConnection {
    /// Where it went, without the port. All calls of an app are one place, wherever their servers are.
    pub(crate) fn place(&self) -> Destination {
        if self.is_call {
            return Destination::CALLS;
        }
        Destination { port: None, ..Destination::of(&self.connection()) }
    }

    pub fn connection(&self) -> Connection {
        let Self { program, host, address, is_call, .. } = self;
        Connection { app: program.clone(), host: host.clone(), address: *address, is_call: *is_call }
    }

    /// Nothing if nobody has counted the seconds.
    pub(crate) fn downloaded(&self) -> Downloaded {
        let of = |seconds| Downloaded { bytes: self.received, seconds, most: self.max_speed };
        self.download_seconds.map(of).unwrap_or_default()
    }

    /// The web address. HTTPS hides everything but the host. None if it isn't for a web page.
    pub fn url(&self) -> Option<String> {
        let port = self.address.port();
        if self.path.is_none() && port == 443 {
            return Some(format!("https://{}/", self.host.as_ref()?));
        }
        let path = self.path.as_ref()?;
        let host = match (&self.host, self.address) {
            (Some(host), _) if port == 80 => host.to_string(),
            (Some(host), _) => format!("{host}:{port}"),
            (None, SocketAddr::V4(address)) if port == 80 => address.ip().to_string(),
            (None, address) => address.to_string(),
        };
        Some(format!("http://{host}{path}"))
    }
}

/// The names of the scripts and programs in `LoggedConnection::started_by`, without their folders.
pub fn short_names(started_by: &str) -> String {
    let short = |part: &str| {
        let path = part.split_once(" (").map_or(part, |(script, _)| script);
        file_name(path).to_string()
    };
    started_by.split(" < ").map(short).collect::<Vec<_>>().join(", ")
}

/// What the firewall keeps until it is in a file.
pub(crate) struct ConnectionLog {
    folder: PathBuf,
    /// The day that the open connections belong to.
    day: Day,
    open: Vec<OpenConnection>,
    gauges: Gauges,
    /// Whose downloads have counted this second.
    counted: HashSet<Downloader>,
    /// The lines of those that have ended, by the day that they belong to.
    ended: BTreeMap<Day, String>,
}

/// A program, what started it, and where it downloads from.
type Downloader = (AppPath, String, Destination);

/// The bytes of an open connection so far.
#[derive(Default)]
pub(crate) struct Traffic {
    pub(crate) sent: AtomicU64,
    pub(crate) received: AtomicU64,
}

struct OpenConnection {
    logged: LoggedConnection,
    start: Instant,
    traffic: Arc<Traffic>,
    /// The bytes sent and received on the days before.
    before: [u64; 2],
    /// The bytes that have arrived in this second.
    arrived: u64,
}

impl OpenConnection {
    /// The bytes sent and received today.
    fn bytes(&self) -> [u64; 2] {
        let Traffic { sent, received } = &*self.traffic;
        [sent.load(Ordering::Relaxed) - self.before[0], received.load(Ordering::Relaxed) - self.before[1]]
    }

    /// Notes the traffic since the last time.
    fn measure(&mut self, gauges: &mut Gauges) {
        let [sent, received] = self.bytes();
        let new = received - self.logged.received;
        gauges.add(&self.logged.connection(), new);
        self.arrived += new;
        (self.logged.sent, self.logged.received) = (sent, received);
    }

    /// Notes the speed, and this second if it is one of a download.
    fn note(&mut self, gauges: &Gauges, counted: &mut HashSet<Downloader>) {
        let connection = self.logged.connection();
        self.logged.speed = gauges.speed(&connection);
        let has_arrived = mem::take(&mut self.arrived) > 0;
        let Some(speed) = gauges.download(&connection).filter(|_| has_arrived) else { return };
        self.logged.max_speed = self.logged.max_speed.max(speed);
        let destination = Destination::of(&connection);
        if counted.insert((connection.app, self.logged.started_by.clone(), destination)) {
            *self.logged.download_seconds.get_or_insert_default() += 1;
        }
    }

    fn ended(mut self, gauges: &mut Gauges, counted: &mut HashSet<Downloader>) -> LoggedConnection {
        self.measure(gauges);
        self.note(gauges, counted);
        self.up_to_now()
    }

    fn up_to_now(&self) -> LoggedConnection {
        let seconds = self.start.elapsed().as_secs();
        LoggedConnection { seconds, is_open: false, speed: 0, ..self.logged.clone() }
    }

    /// Begins from zero. Returns what has happened on the day before.
    fn begin_day(&mut self, now: Moment) -> LoggedConnection {
        let day_before = self.up_to_now();
        self.start = Instant::now();
        self.before = [self.before[0] + day_before.sent, self.before[1] + day_before.received];
        (self.logged.start, self.logged.sent, self.logged.received) = (now, 0, 0);
        (self.logged.download_seconds, self.logged.max_speed) = (Some(0), 0);
        day_before
    }
}

impl ConnectionLog {
    pub(crate) fn new(folder: PathBuf, today: Day) -> Self {
        let (open, gauges, counted, ended) = Default::default();
        Self { folder, day: today, open, gauges, counted, ended }
    }

    /// The connection adds its bytes to this.
    pub(crate) fn open(&mut self, logged: LoggedConnection) -> Arc<Traffic> {
        let traffic = Arc::<Traffic>::default();
        self.open.push(OpenConnection {
            logged,
            start: Instant::now(),
            traffic: traffic.clone(),
            before: [0, 0],
            arrived: 0,
        });
        traffic
    }

    /// Another address of the host has answered than the one that the app wanted.
    pub(crate) fn move_to(&mut self, address: SocketAddr, traffic: &Arc<Traffic>) {
        if let Some(open) = self.open.iter_mut().find(|open| Arc::ptr_eq(&open.traffic, traffic)) {
            open.logged.address = address;
        }
    }

    pub(crate) fn end(&mut self, traffic: &Arc<Traffic>) {
        if let Some(index) = self.open.iter().position(|open| Arc::ptr_eq(&open.traffic, traffic)) {
            let ended = self.open.swap_remove(index).ended(&mut self.gauges, &mut self.counted);
            self.add(&ended);
        }
    }

    /// Another entry knows more about this connection.
    pub(crate) fn withdraw(&mut self, traffic: &Arc<Traffic>) {
        self.open.retain(|open| !Arc::ptr_eq(&open.traffic, traffic));
    }

    /// Measures the last second.
    pub(crate) fn tick(&mut self, now: Moment) {
        self.open.iter_mut().for_each(|open| open.measure(&mut self.gauges));
        self.open.iter_mut().for_each(|open| open.note(&self.gauges, &mut self.counted));
        if now.day != self.day {
            self.begin_day(now);
        }
        self.counted.clear();
        self.gauges.turn();
    }

    /// Each app and host whose download is too fast for one of these rules, over all connections between them.
    pub(crate) fn too_fast(&self, rules: &Rules, now: Moment) -> Vec<(Rule, Pause)> {
        too_fast(rules, self.gauges.all(), now)
    }

    /// Each day has its own part of the connections that are open at midnight.
    fn begin_day(&mut self, now: Moment) {
        let parts: Vec<LoggedConnection> = self.open.iter_mut().map(|open| open.begin_day(now)).collect();
        parts.iter().for_each(|part| self.add(part));
        self.day = now.day;
    }

    /// What it has measured for these connections doesn't count any more.
    pub(crate) fn forget_speed(&mut self, rule: &Rule) {
        self.gauges.forget(rule);
    }

    pub(crate) fn add(&mut self, connection: &LoggedConnection) {
        *self.ended.entry(connection.start.day).or_default() += &format!("{connection}\n");
    }

    /// Writes down the connections that have ended.
    pub(crate) fn save(&mut self) -> io::Result<()> {
        while let Some((day, lines)) = self.ended.first_key_value() {
            let file = self.folder.join(day.to_string());
            fs::create_dir_all(&self.folder)?;
            OpenOptions::new().append(true).create(true).open(file)?.write_all(lines.as_bytes())?;
            self.ended.pop_first();
        }
        Ok(())
    }

    /// What is still open begins from zero.
    pub(crate) fn forget(&mut self, now: Moment) -> io::Result<()> {
        self.open.iter_mut().for_each(|open| drop(open.begin_day(now)));
        self.ended.clear();
        records::forget(&self.folder)
    }

    /// Deletes what is too old, and then the oldest until the rest is small enough.
    pub(crate) fn limit(&self, limit: &LogLimit, now: Moment) -> io::Result<()> {
        let (size, file) = (self.size(), |day: Day| self.folder.join(day.to_string()));
        let (gone, rest) = size.0.split_at(limit.surplus(&size, now));
        gone.iter().try_for_each(|(day, _)| fs::remove_file(file(*day)))?;
        match rest {
            [(day, bytes)] if limit.bytes().is_some_and(|limit| *bytes > limit) => {
                records::cut(&file(*day), bytes - limit.bytes().unwrap_or_default() / 2)
            }
            [(day, _), ..] if limit.starts_within(*day, now) => forget_lines(&file(*day), limit, now),
            _ => Ok(()),
        }
    }

    /// What is in its files.
    pub(crate) fn size(&self) -> LogSize {
        LogSize(records::sizes(&self.folder))
    }

    /// Writes down the open connections too, as if they ended now.
    pub(crate) fn save_all(&mut self) -> io::Result<()> {
        for connection in std::mem::take(&mut self.open) {
            let ended = connection.ended(&mut self.gauges, &mut self.counted);
            self.add(&ended);
        }
        self.save()
    }

    pub(crate) fn open_connections(&self) -> String {
        let now = |open: &OpenConnection| {
            let [sent, received] = open.bytes();
            LoggedConnection { seconds: open.start.elapsed().as_secs(), sent, received, ..open.logged.clone() }
        };
        self.open.iter().map(|open| format!("{}\n", now(open))).collect()
    }

    pub(crate) fn files(&self, days: &RangeInclusive<Day>) -> Vec<(Day, PathBuf)> {
        records::within(&self.folder, days)
    }
}

/// The lines of a day come in the order in which their connections have ended. Those from before the limit go, but not one
/// by one, because each time writes the whole file again.
fn forget_lines(file: &Path, limit: &LogLimit, now: Moment) -> io::Result<()> {
    let is_old = |line: &str, spare| line_end(line).is_none_or(|end| limit.is_over(end, spare, now));
    let mut lines = BufReader::new(File::open(file)?).lines();
    if !lines.next().transpose()?.is_some_and(|line| is_old(&line, limit.spare())) {
        return Ok(());
    }
    let mut bytes = 0;
    for line in BufReader::new(File::open(file)?).lines() {
        let line = line?;
        if !is_old(&line, 0) {
            break;
        }
        bytes += line.len() as u64 + 1;
    }
    records::cut(file, bytes)
}

/// When the connection has ended, in seconds as of `Moment::seconds`.
fn line_end(line: &str) -> Option<i64> {
    let mut parts = line.split('\t');
    let (start, seconds) = (parts.next()?.parse::<Moment>().ok()?, parts.next()?.parse::<i64>().ok()?);
    Some(start.seconds() + seconds)
}

/// The script that a shell or another interpreter runs, from the arguments of a process as the kernel hands
/// them out. Commands within the arguments stay out, because they can hold passwords.
pub fn script_of(process: &[u8]) -> Option<String> {
    const INTERPRETERS: [&str; 11] =
        ["bash", "dash", "ksh", "node", "osascript", "perl", "php", "python", "ruby", "sh", "zsh"];
    let (count, rest) = process.split_first_chunk()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let mut words = rest.split(|&byte| byte == 0).filter(|word| !word.is_empty());
    let program = std::str::from_utf8(words.next()?).ok()?.rsplit('/').next()?;
    let program = program.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
    if !INTERPRETERS.contains(&program) {
        return None;
    }
    for word in words.take(count).skip(1) {
        let word = std::str::from_utf8(word).ok()?;
        if ["-c", "-m"].contains(&word) || (word == "-e" && !program.ends_with("sh")) {
            return None;
        }
        if !word.starts_with('-') {
            return Some(word.replace(char::is_control, " "));
        }
    }
    None
}

/// The same on Windows, from the words of a command line. Programs there have many options with a value of their own, so the
/// ending says what a script is.
pub fn script_on_windows(words: &[String]) -> Option<String> {
    const INTERPRETERS: [&str; 14] = [
        "bash",
        "cmd",
        "cscript",
        "node",
        "perl",
        "php",
        "powershell",
        "pwsh",
        "py",
        "python",
        "pythonw",
        "ruby",
        "sh",
        "wscript",
    ];
    const ENDINGS: [&str; 15] =
        ["bat", "cjs", "cmd", "js", "mjs", "php", "pl", "ps1", "py", "pyw", "rb", "sh", "ts", "vbs", "wsf"];
    // What comes after these is a command.
    const COMMANDS: [&str; 8] = ["-c", "-command", "-e", "-ec", "-enc", "-encodedcommand", "-m", "--eval"];
    let (program, words) = words.split_first()?;
    let program = program.rsplit(['\\', '/']).next()?.to_lowercase();
    if !INTERPRETERS.contains(&program.trim_end_matches(".exe")) {
        return None;
    }
    let is_script = |word: &str| {
        let ending = word.rsplit_once('.').map(|(_, ending)| ending.to_lowercase());
        ending.is_some_and(|ending| ENDINGS.contains(&ending.as_str()))
    };
    let words = words.iter().take_while(|word| !COMMANDS.contains(&word.to_lowercase().as_str()));
    let script = words.map(|word| word.trim_matches('"')).find(|word| is_script(word))?;
    Some(script.replace(char::is_control, " "))
}

impl FromStr for LoggedConnection {
    type Err = Invalid;

    fn from_str(line: &str) -> Result<Self, Invalid> {
        fn read<T: FromStr>(text: &str) -> Result<T, Invalid> {
            text.parse().map_err(|_| Invalid)
        }
        let words: Vec<&str> = line.split('\t').collect();
        let [start, seconds, action, program, started_by, host, address, path, sent, received, ref rest @ ..] =
            words[..]
        else {
            return Err(Invalid);
        };
        let optional = |text: &'_ str| (text != "-").then(|| text.to_string());
        Ok(Self {
            start: read(start)?,
            seconds: read(seconds.strip_suffix('+').unwrap_or(seconds))?,
            is_open: seconds.ends_with('+'),
            action: read(action)?,
            program: read(program)?,
            started_by: optional(started_by).unwrap_or_default(),
            signer: rest.first().copied().and_then(optional).map(|signer| read(&signer)).transpose()?,
            list: rest.get(1).copied().and_then(optional),
            is_call: rest.get(2) == Some(&CALL), // version 0.6 has written its highest averages there
            speed: rest.get(3).copied().and_then(optional).map(|speed| read(&speed)).transpose()?.unwrap_or_default(),
            download_seconds: rest.get(4).copied().and_then(optional).map(|seconds| read(&seconds)).transpose()?,
            proxy: rest.get(5).copied().and_then(optional).map(|name| read(&name)).transpose()?,
            max_speed: rest.get(6).copied().and_then(optional).map(|most| read(&most)).transpose()?.unwrap_or_default(),
            host: optional(host).map(|host| read(&host)).transpose()?,
            address: read(address)?,
            path: optional(path),
            sent: read(sent)?,
            received: read(received)?,
        })
    }
}

/// The parts are apart by tabs, which none of them can hold. A dash stands for nothing, and a plus behind the seconds for
/// a connection that is still open.
impl fmt::Display for LoggedConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { start, seconds, action, program, address, sent, received, .. } = self;
        let more = if self.is_open { "+" } else { "" };
        let started_by = if self.started_by.is_empty() { "-" } else { &self.started_by };
        let host = self.host.as_ref().map_or("-", Hostname::as_str);
        let path = self.path.as_deref().unwrap_or("-");
        let signer = self.signer.as_ref().map_or("-".to_string(), Signer::to_string);
        let list = self.list.as_deref().unwrap_or("-");
        let kind = if self.is_call { CALL } else { "-" };
        let speed = if self.speed == 0 { "-".to_string() } else { self.speed.to_string() };
        let download_seconds = self.download_seconds.map_or("-".to_string(), |seconds| seconds.to_string());
        write!(
            formatter,
            "{start}\t{seconds}{more}\t{action}\t{program}\t{started_by}\t{host}\t{address}\t{path}\t{sent}\t{received}\t{signer}\t{list}\t{kind}\t{speed}\t{download_seconds}"
        )?;
        match (&self.proxy, self.max_speed) {
            (None, 0) => Ok(()),
            (Some(proxy), 0) => write!(formatter, "\t{proxy}"),
            (Some(proxy), most) => write!(formatter, "\t{proxy}\t{most}"),
            (None, most) => write!(formatter, "\t-\t{most}"),
        }
    }
}
