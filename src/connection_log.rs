//! The log of all connections. A file for each day keeps them, one on each line.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::{Action, AppPath, Day, Hostname, Invalid, Moment, activity};

const DAYS_KEPT: i64 = 30;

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
    pub host: Option<Hostname>,
    pub address: SocketAddr,
    /// The path of the first page, in plain HTTP.
    pub path: Option<String>,
    pub sent: u64,
    pub received: u64,
}

impl LoggedConnection {
    /// Asks a running firewall for the connections of the last days, today included. The open ones come last.
    pub fn read(socket: impl AsRef<Path>, days: u16) -> io::Result<Vec<Self>> {
        let log = activity::ask(socket.as_ref(), &format!("log {days}"))?;
        Ok(log.lines().filter_map(|line| line.parse().ok()).collect())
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

/// What the firewall keeps until it is in a file.
pub(crate) struct ConnectionLog {
    folder: PathBuf,
    open: Vec<Arc<OpenConnection>>,
    ended: String,
}

pub(crate) struct OpenConnection {
    logged: LoggedConnection,
    start: Instant,
    pub(crate) sent: AtomicU64,
    pub(crate) received: AtomicU64,
}

impl OpenConnection {
    fn now(&self) -> LoggedConnection {
        let (sent, received) = (self.sent.load(Ordering::Relaxed), self.received.load(Ordering::Relaxed));
        LoggedConnection { sent, received, ..self.logged.clone() }
    }

    fn ended(&self) -> LoggedConnection {
        LoggedConnection { seconds: Some(self.start.elapsed().as_secs()), ..self.now() }
    }
}

impl ConnectionLog {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder, open: Vec::new(), ended: String::new() }
    }

    pub(crate) fn open(&mut self, logged: LoggedConnection) -> Arc<OpenConnection> {
        let (sent, received) = (AtomicU64::default(), AtomicU64::default());
        let connection = Arc::new(OpenConnection { logged, start: Instant::now(), sent, received });
        self.open.push(connection.clone());
        connection
    }

    pub(crate) fn end(&mut self, connection: &Arc<OpenConnection>) {
        self.open.retain(|open| !Arc::ptr_eq(open, connection));
        self.add(&connection.ended());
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
            fs::create_dir_all(&self.folder)?;
            for (day, old) in self.files()? {
                if today.number() - day.number() >= DAYS_KEPT {
                    fs::remove_file(old)?;
                }
            }
        }
        OpenOptions::new().append(true).create(true).open(file)?.write_all(self.ended.as_bytes())?;
        self.ended.clear();
        Ok(())
    }

    /// Writes down the open connections too, as if they ended now.
    pub(crate) fn save_all(&mut self, today: Day) -> io::Result<()> {
        for connection in std::mem::take(&mut self.open) {
            self.add(&connection.ended());
        }
        self.save(today)
    }

    pub(crate) fn open_connections(&self) -> String {
        self.open.iter().map(|connection| format!("{}\n", connection.now())).collect()
    }

    /// The files of the last days, today included, from the oldest on.
    pub(crate) fn recent_files(&self, today: Day, days: u16) -> Vec<PathBuf> {
        let mut files = self.files().unwrap_or_default();
        files.retain(|(day, _)| (0..i64::from(days)).contains(&(today.number() - day.number())));
        files.sort();
        files.into_iter().map(|(_, file)| file).collect()
    }

    fn files(&self) -> io::Result<Vec<(Day, PathBuf)>> {
        let paths = fs::read_dir(&self.folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
        let day = |path: &PathBuf| path.file_name()?.to_str()?.parse().ok();
        Ok(paths.into_iter().filter_map(|path| Some((day(&path)?, path))).collect())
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
        let [start, seconds, action, program, started_by, host, address, path, sent, received] = words[..] else {
            return Err(Invalid);
        };
        let optional = |text: &'_ str| (text != "-").then(|| text.to_string());
        Ok(Self {
            start: read(start)?,
            seconds: optional(seconds).map(|seconds| read(&seconds)).transpose()?,
            action: read(action)?,
            program: read(program)?,
            started_by: optional(started_by).unwrap_or_default(),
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
        let Self { start, action, program, address, sent, received, .. } = self;
        let seconds = self.seconds.map_or("-".to_string(), |seconds| seconds.to_string());
        let started_by = if self.started_by.is_empty() { "-" } else { &self.started_by };
        let host = self.host.as_ref().map_or("-", Hostname::as_str);
        let path = self.path.as_deref().unwrap_or("-");
        write!(
            formatter,
            "{start}\t{seconds}\t{action}\t{program}\t{started_by}\t{host}\t{address}\t{path}\t{sent}\t{received}"
        )
    }
}
