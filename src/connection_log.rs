//! The log of all connections. A file for each day keeps them, one on each line.

use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::download_speed::Gauges;
use crate::{
    Action, AppPath, Connection, Day, DownloadSpeed, Hostname, Invalid, LogLimit, Moment, Rule, Signer, activity,
    records,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedConnection {
    pub start: Moment,
    /// How long it lasted. None if it is still open.
    pub seconds: Option<u64>,
    pub action: Action,
    /// The program itself, which can be a helper inside an app.
    pub program: AppPath,
    /// The programs and scripts that led to it, the nearest first. Empty if macOS started it.
    pub started_by: String,
    /// None in the logs of versions that didn't look.
    pub signer: Option<Signer>,
    pub host: Option<Hostname>,
    pub address: SocketAddr,
    /// The path of the first page, in plain HTTP.
    pub path: Option<String>,
    pub sent: u64,
    pub received: u64,
    /// The blocklist that is the reason for blocking it.
    pub list: Option<String>,
    /// The highest speed at which the program downloaded from there meanwhile, over all its connections to it.
    pub top_speed: DownloadSpeed,
    /// The speed right now. It is zero once the connection has ended.
    pub speed: DownloadSpeed,
}

impl LoggedConnection {
    /// Asks a running firewall for the connections of the last days, today included. The open ones come last.
    pub fn read(socket: impl AsRef<Path>, days: u16) -> io::Result<Vec<Self>> {
        let log = activity::ask(socket.as_ref(), &format!("log {days}"))?;
        Ok(log.lines().filter_map(|line| line.parse().ok()).collect())
    }

    pub fn connection(&self) -> Connection {
        Connection { app: self.program.clone(), host: self.host.clone(), address: self.address }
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
        path.rsplit('/').next().unwrap_or_default().to_string()
    };
    started_by.split(" < ").map(short).collect::<Vec<_>>().join(", ")
}

/// What the firewall keeps until it is in a file.
pub(crate) struct ConnectionLog {
    folder: PathBuf,
    open: Vec<OpenConnection>,
    gauges: Gauges,
    ended: String,
}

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
}

impl OpenConnection {
    /// Notes the traffic since the last time.
    fn measure(&mut self, gauges: &mut Gauges) {
        let received = self.traffic.received.load(Ordering::Relaxed);
        gauges.add(&self.logged.connection(), received - self.logged.received);
        (self.logged.sent, self.logged.received) = (self.traffic.sent.load(Ordering::Relaxed), received);
    }

    fn note_speed(&mut self, gauges: &Gauges) {
        self.logged.speed = gauges.speed(&self.logged.connection());
        self.logged.top_speed = self.logged.top_speed.max(self.logged.speed);
    }

    fn ended(mut self, gauges: &mut Gauges) -> LoggedConnection {
        self.measure(gauges);
        self.note_speed(gauges);
        let seconds = Some(self.start.elapsed().as_secs());
        LoggedConnection { seconds, speed: DownloadSpeed::default(), ..self.logged }
    }
}

impl ConnectionLog {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder, open: Vec::new(), gauges: Gauges::default(), ended: String::new() }
    }

    /// The connection adds its bytes to this.
    pub(crate) fn open(&mut self, logged: LoggedConnection) -> Arc<Traffic> {
        let traffic = Arc::<Traffic>::default();
        self.open.push(OpenConnection { logged, start: Instant::now(), traffic: traffic.clone() });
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
            let ended = self.open.swap_remove(index).ended(&mut self.gauges);
            self.add(&ended);
        }
    }

    /// Measures the last second. Returns how fast each app downloads from each host now, over all its connections.
    pub(crate) fn tick(&mut self) -> Vec<(Connection, DownloadSpeed)> {
        self.open.iter_mut().for_each(|open| open.measure(&mut self.gauges));
        self.open.iter_mut().for_each(|open| open.note_speed(&self.gauges));
        let downloads = self.gauges.all().collect();
        self.gauges.turn();
        downloads
    }

    /// What it has measured for these connections doesn't count any more.
    pub(crate) fn forget_speed(&mut self, rule: &Rule) {
        self.gauges.forget(rule);
    }

    pub(crate) fn add(&mut self, connection: &LoggedConnection) {
        self.ended += &format!("{connection}\n");
    }

    /// Writes down the connections that have ended.
    pub(crate) fn save(&mut self, today: Day) -> io::Result<()> {
        if self.ended.is_empty() {
            return Ok(());
        }
        let file = self.folder.join(today.to_string());
        if !file.exists() {
            records::tidy(&self.folder, today, LogLimit::DAYS)?;
        }
        OpenOptions::new().append(true).create(true).open(file)?.write_all(self.ended.as_bytes())?;
        self.ended.clear();
        Ok(())
    }

    pub(crate) fn limit(&self, today: Day, limit: LogLimit) -> io::Result<()> {
        records::limit(&self.folder, today, limit.days, limit.bytes)
    }

    /// The bytes in its files.
    pub(crate) fn size(&self) -> u64 {
        records::size(&self.folder)
    }

    /// Writes down the open connections too, as if they ended now.
    pub(crate) fn save_all(&mut self, today: Day) -> io::Result<()> {
        for connection in std::mem::take(&mut self.open) {
            let ended = connection.ended(&mut self.gauges);
            self.add(&ended);
        }
        self.save(today)
    }

    pub(crate) fn open_connections(&self) -> String {
        let now = |open: &OpenConnection| {
            let [sent, received] =
                [&open.traffic.sent, &open.traffic.received].map(|bytes| bytes.load(Ordering::Relaxed));
            LoggedConnection { sent, received, ..open.logged.clone() }
        };
        self.open.iter().map(|open| format!("{}\n", now(open))).collect()
    }

    pub(crate) fn recent_files(&self, today: Day, days: u16) -> Vec<(Day, PathBuf)> {
        records::recent(&self.folder, today, days)
    }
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
            seconds: optional(seconds).map(|seconds| read(&seconds)).transpose()?,
            action: read(action)?,
            program: read(program)?,
            started_by: optional(started_by).unwrap_or_default(),
            signer: rest.first().copied().and_then(optional).map(|signer| read(&signer)).transpose()?,
            list: rest.get(1).copied().and_then(optional),
            top_speed: rest.get(2).map(|speed| read(speed)).transpose()?.unwrap_or_default(),
            speed: rest.get(3).map(|speed| read(speed)).transpose()?.unwrap_or_default(),
            host: optional(host).map(|host| read(&host)).transpose()?,
            address: read(address)?,
            path: optional(path),
            sent: read(sent)?,
            received: read(received)?,
        })
    }
}

/// The parts are apart by tabs, which none of them can hold. A dash stands for nothing.
impl fmt::Display for LoggedConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { start, action, program, address, sent, received, top_speed, speed, .. } = self;
        let seconds = self.seconds.map_or("-".to_string(), |seconds| seconds.to_string());
        let started_by = if self.started_by.is_empty() { "-" } else { &self.started_by };
        let host = self.host.as_ref().map_or("-", Hostname::as_str);
        let path = self.path.as_deref().unwrap_or("-");
        let signer = self.signer.as_ref().map_or("-".to_string(), Signer::to_string);
        let list = self.list.as_deref().unwrap_or("-");
        write!(
            formatter,
            "{start}\t{seconds}\t{action}\t{program}\t{started_by}\t{host}\t{address}\t{path}\t{sent}\t{received}\t{signer}\t{list}\t{top_speed}\t{speed}"
        )
    }
}
