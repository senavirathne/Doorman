//! The firewall's decisions and relaying, with real sockets on this machine and a stand-in for macOS.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, BufRead as _, ErrorKind, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use doorman::{
    Action, Activity, AiApps, Answer, AppPath, BlockedApps, BlocklistStatus, Connection, Country, DataUse, Day, DayUse,
    Days, Difference, Download, Downloaded, Firewall, Flow, Hostname, KeepLog, Kind, LimitEnded, LimitUse, ListAddress,
    ListName, ListSource, ListsInUse, LocalClient, LocalListener, LocalStream, Log, LogLimit, LogNotice, LogSize,
    LoggedConnection, MailAddress, Moment, Network, NewLimit, News, NotChanged, OS, Obstacle, OlderConnection, Origin,
    OwnLists, PC, Part, PlaceUse, Profiles, Protection, Proxies, ProxyName, ProxyTest, Purpose, Question,
    REPORT_ADDRESS, Router, RulesFile, Scope, Server, Settings, Signer, Site, Snapshot, Snapshots, Stopped,
    StreamingSites, Subject, System, Unverified, WarningKind, WayOut, command_line, connect_from, read_text, summarize,
    uninstalled_text, user_folder, usual_source,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, copy_bidirectional, duplex};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

/// Who was asked, and what.
type Asked = (Option<u32>, Question);
/// From an own address, or from the usual one, to a server.
type Route = (Option<IpAddr>, SocketAddr);

/// Every connection comes from this app, at first curl, and wants to reach `server`.
#[derive(Clone)]
struct FakeMac {
    app: Arc<Mutex<&'static str>>,
    server: Option<SocketAddr>,
    answers: Arc<Mutex<VecDeque<Option<Answer>>>>,
    log: Arc<Mutex<Vec<String>>>,
    /// What a report has of it.
    problems: Arc<Mutex<Vec<String>>>,
    /// What is in the file with the mail address for reports.
    report_address: Arc<Mutex<&'static str>>,
    now: Arc<Mutex<Moment>>,
    routers: Arc<Mutex<Vec<Router>>>,
    way_out: Arc<Mutex<Option<WayOut>>>,
    is_running: Arc<AtomicBool>,
    notices: Arc<Mutex<Vec<Notice>>>,
    /// The text of every other blocklist, and its version.
    blocklist: Arc<Mutex<Option<(String, u32)>>>,
    /// Those at certain addresses.
    blocklists: Arc<Mutex<BTreeMap<String, (String, u32)>>>,
    signer: Arc<Mutex<Signer>>,
    /// Whether macOS takes its time to find out.
    checks_signature: Arc<AtomicBool>,
    /// Who sends each message to the firewall's socket, if it is Doorman's app.
    senders: Arc<Mutex<VecDeque<[u32; 8]>>>,
    /// What someone had to approve, and which user was asked.
    questions: Arc<Mutex<Vec<Asked>>>,
    says_no: Arc<AtomicBool>,
    /// Whether nobody has answered yet.
    thinks: Arc<AtomicBool>,
    has_quit: Arc<AtomicBool>,
    is_app_gone: Arc<AtomicBool>,
    /// Whether the rules had to go too.
    uninstalled: Arc<Mutex<Option<bool>>>,
    /// The programs that lead to each request, if they are others than usual.
    started_by: Arc<Mutex<Option<String>>>,
    /// Of every host.
    addresses: Arc<Mutex<Vec<IpAddr>>>,
    /// Those of own addresses that aren't at "en0".
    interfaces: Arc<Mutex<BTreeMap<IpAddr, String>>>,
    /// None if the kernel doesn't tell.
    flows: Arc<Mutex<Option<Vec<Flow>>>>,
    /// The apps that use a port for UDP.
    sockets: Arc<Mutex<BTreeMap<u16, &'static str>>>,
    /// The app's process, and those that led to it.
    processes: Arc<Mutex<Vec<i32>>>,
    /// The programs that accept connections at a port.
    servers: Arc<Mutex<BTreeMap<u16, Server>>>,
    /// Of every server.
    country: Arc<Mutex<Option<Country>>>,
    /// The ports that can only reach one address, and that one.
    other_ends: Arc<Mutex<BTreeMap<u16, SocketAddr>>>,
    /// Those that apps have opened while Doorman wasn't running. None if the kernel doesn't tell.
    older_connections: Arc<Mutex<Option<Vec<OlderConnection>>>>,
    /// How often Doorman has looked at the flows.
    looks: Arc<AtomicU32>,
    /// The bytes that are left on the disk.
    free_space: Arc<AtomicU64>,
    /// How Doorman has connected.
    connected: Arc<Mutex<Vec<Route>>>,
}

/// What Doorman has told the person at the Mac, until it's over.
struct Notice {
    title: String,
    is_over: Box<dyn Fn() -> bool + Send>,
}

impl FakeMac {
    fn notices(&self) -> Vec<String> {
        self.notices.lock().unwrap().iter().map(|notice| notice.title.clone()).collect()
    }

    fn origin(&self) -> io::Result<Option<Origin>> {
        let address = self.server.ok_or_else(|| io::Error::other("no such process"))?;
        let (app, processes) = (self.app.lock().unwrap().parse().ok(), self.processes.lock().unwrap().clone());
        Ok(app.map(|app| Origin { app, started_by: "/bin/zsh".into(), processes, address }))
    }

    /// If nobody closes one.
    fn open_notices(&self) -> Vec<String> {
        let notices = self.notices.lock().unwrap();
        notices.iter().filter(|notice| !(notice.is_over)()).map(|notice| notice.title.clone()).collect()
    }
}

impl System for FakeMac {
    fn approve(&self, user: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged> {
        self.questions.lock().unwrap().push((user, question.clone()));
        while self.thinks.load(Ordering::Relaxed) {
            if is_over() {
                return Err(NotChanged::Problem("Nobody waits for the answer any more.".to_string()));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.says_no.load(Ordering::Relaxed) { Err(NotChanged::Cancelled) } else { Ok(()) }
    }

    fn quit(&self) -> io::Result<()> {
        self.has_quit.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn is_app_gone(&self) -> bool {
        self.is_app_gone.load(Ordering::Relaxed)
    }

    fn uninstall(&self, everything: bool) -> io::Result<()> {
        *self.uninstalled.lock().unwrap() = Some(everything);
        Ok(())
    }

    fn signer(&self, _: &Origin) -> Signer {
        while self.checks_signature.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.signer.lock().unwrap().clone()
    }

    fn ask(
        &self,
        connection: &Connection,
        Origin { started_by, .. }: &Origin,
        signer: &Signer,
        is_settled: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        self.log(&format!("asked about {}, started by {started_by}, signed by {signer}", connection.address.port()));
        std::thread::sleep(Duration::from_millis(200)); // long enough for others to queue up
        if let Some(answer) = self.answers.lock().unwrap().pop_front() {
            return answer;
        }
        // Nobody is at the Mac.
        let start = Instant::now();
        while !is_settled() {
            assert!(start.elapsed() < Duration::from_secs(5), "one answer for each alert");
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    fn ask_about_signer(&self, app: &AppPath, expected: &Signer, found: &Signer) -> Option<Action> {
        self.log(&format!("asked about {app}, signed by {found} instead of {expected}"));
        self.answers.lock().unwrap().pop_front().expect("one answer for each alert").map(|answer| answer.action)
    }

    fn download(&self, address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
        self.log(&format!("asked {address} for {known:?}"));
        let one = self.blocklists.lock().unwrap().get(&address.to_string()).cloned();
        let Some((text, version)) = one.or_else(|| self.blocklist.lock().unwrap().clone()) else {
            return Err(io::Error::other("offline"));
        };
        let version = Some(version.to_string());
        if known == version.as_deref() { Ok(Download::Unchanged) } else { Ok(Download::New { text, version }) }
    }

    fn addresses(&self, _: &Hostname) -> io::Result<Vec<IpAddr>> {
        Ok(self.addresses.lock().unwrap().clone())
    }

    async fn connect(&self, from: Option<IpAddr>, to: SocketAddr) -> io::Result<TcpStream> {
        self.connected.lock().unwrap().push((from, to));
        connect_from(from, to).await
    }

    fn network(&self, from: Option<IpAddr>, to: SocketAddr) -> Option<String> {
        let own_address = from.or_else(|| usual_source(to))?;
        Some(self.interfaces.lock().unwrap().get(&own_address).cloned().unwrap_or("en0".into()))
    }

    fn is_own_address(&self, _: IpAddr) -> bool {
        true
    }

    fn page(&self, address: &str) -> io::Result<Vec<u8>> {
        self.log(&format!("asked for {address}"));
        if address.contains("down.example") {
            return Err(io::Error::other("no answer"));
        }
        let has_image = address.ends_with(".png") || address == "https://www.facebook.com/favicon.ico";
        Ok(match address {
            REPORT_ADDRESS => self.report_address.lock().unwrap().as_bytes().to_vec(),
            _ if has_image => [&[0x89][..], format!("PNG {address}").as_bytes()].concat(),
            "https://header.example/" => b"<head><link rel=icon href=https://cdn.example.net/a.png></head>".to_vec(),
            "https://tracker.example/" => b"<head><link rel=icon href=https://x.ads.com/a.png></head>".to_vec(),
            _ => b"<head></head>There is no such page.".to_vec(),
        })
    }

    fn tell(&self, title: &str, _: &str, is_over: Box<dyn Fn() -> bool + Send>) {
        self.notices.lock().unwrap().push(Notice { title: title.to_string(), is_over });
    }

    fn free_space(&self) -> io::Result<u64> {
        Ok(self.free_space.load(Ordering::Relaxed))
    }

    fn log(&self, message: &str) {
        self.log.lock().unwrap().push(message.to_string());
    }

    fn log_problem(&self, problem: &str, details: &str) {
        self.problems.lock().unwrap().push(problem.to_string());
        self.log(&format!("{problem} ({details})"));
    }

    fn now(&self) -> Moment {
        *self.now.lock().unwrap()
    }

    fn own_app(&self, _: &LocalClient) -> Option<[u32; 8]> {
        self.senders.lock().unwrap().pop_front()
    }

    fn started_by(&self, _: &LocalClient) -> String {
        let usual = "/bin/zsh < /opt/claude < /Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";
        self.started_by.lock().unwrap().clone().unwrap_or(usual.to_string())
    }

    fn is_running(&self, app: &AppPath) -> bool {
        assert_eq!(app.as_str(), "/usr/bin/curl");
        self.is_running.load(Ordering::Relaxed)
    }

    fn routers(&self) -> Vec<Router> {
        self.routers.lock().unwrap().clone()
    }

    fn way_out(&self) -> Option<WayOut> {
        *self.way_out.lock().unwrap()
    }

    fn flows(&self) -> io::Result<Vec<Flow>> {
        self.looks.fetch_add(1, Ordering::Relaxed);
        self.flows.lock().unwrap().clone().ok_or_else(|| io::Error::other("no such device"))
    }

    fn server_at(&self, address: SocketAddr) -> Option<Server> {
        self.servers.lock().unwrap().get(&address.port()).cloned()
    }

    fn country(&self, _: IpAddr) -> Option<Country> {
        *self.country.lock().unwrap()
    }

    /// Without TLS.
    async fn connect_tls(&self, address: SocketAddr, _: String) -> io::Result<DuplexStream> {
        let mut server = TcpStream::connect(address).await?;
        let (ours, mut theirs) = duplex(1024);
        tokio::spawn(async move { copy_bidirectional(&mut server, &mut theirs).await });
        Ok(ours)
    }

    fn app_of(&self, flow: &Flow) -> Option<AppPath> {
        let port = flow.local.port();
        let can_reach_it = self.other_ends.lock().unwrap().get(&port).is_none_or(|end| *end == flow.remote);
        self.sockets.lock().unwrap().get(&port).filter(|_| can_reach_it).map(|app| app.parse().unwrap())
    }

    fn older_connections(&self) -> io::Result<Vec<OlderConnection>> {
        self.older_connections.lock().unwrap().clone().ok_or_else(|| io::Error::other("no such table"))
    }

    fn udp_ports(&self, app: &AppPath) -> io::Result<BTreeSet<u16>> {
        let sockets = self.sockets.lock().unwrap();
        Ok(sockets.iter().filter(|(_, owner)| **owner == app.as_str()).map(|(port, _)| *port).collect())
    }
}

const CALL: Flow = Flow {
    id: 0,
    interface: String::new(),
    local: SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)), 50_000),
    remote: SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)), 3478),
    bytes: 0,
    counts: false,
};

/// A call to somebody on the internet.
fn call(id: u64, port: u16, bytes: u64) -> Flow {
    Flow { id, bytes, local: SocketAddr::new(CALL.local.ip(), port), counts: true, ..CALL }
}

/// A connection that an app has opened while Doorman wasn't running.
fn older(app: &str, port: u16, remote: &str) -> OlderConnection {
    let local = SocketAddr::new(CALL.local.ip(), port);
    OlderConnection { app: app.parse().unwrap(), local, remote: remote.parse().unwrap() }
}

/// Longer than Doorman waits for what an app says first.
const LATE: Duration = Duration::from_millis(1_300);
const LAST_OF_JANUARY: Day = Day { year: 2027, month: 1, day: 31 };

fn on(day: Day) -> Moment {
    Moment { day, hour: 12, minute: 0, second: 0 }
}

struct Setup {
    mac: FakeMac,
    rules: PathBuf,
    socket: PathBuf,
    usage: PathBuf,
    address: SocketAddr,
    firewall: Arc<Firewall<FakeMac>>,
}

impl Setup {
    async fn new(rules: &str, server: Option<SocketAddr>, answers: &[Option<Answer>]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("doorman-firewall-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::write(&path, rules).unwrap();
        let answers = Arc::new(Mutex::new(answers.iter().copied().collect()));
        let now = Arc::new(Mutex::new(on(LAST_OF_JANUARY)));
        let (log, routers, is_running, notices, blocklist, blocklists) = Default::default();
        let signer = Arc::new(Mutex::new(Signer::Apple));
        let mac = FakeMac {
            app: Arc::new(Mutex::new("/usr/bin/curl")),
            server,
            answers,
            log,
            problems: Arc::default(),
            report_address: Arc::default(),
            now,
            routers,
            way_out: Arc::default(),
            is_running,
            notices,
            blocklist,
            blocklists,
            signer,
            checks_signature: Arc::default(),
            senders: Arc::default(),
            questions: Arc::default(),
            says_no: Arc::default(),
            thinks: Arc::default(),
            has_quit: Arc::default(),
            is_app_gone: Arc::default(),
            uninstalled: Arc::default(),
            started_by: Arc::default(),
            addresses: Arc::default(),
            interfaces: Arc::default(),
            flows: Arc::new(Mutex::new(Some(Vec::new()))),
            sockets: Arc::default(),
            processes: Arc::default(),
            servers: Arc::default(),
            country: Arc::default(),
            other_ends: Arc::default(),
            older_connections: Arc::new(Mutex::new(Some(Vec::new()))),
            looks: Arc::default(),
            free_space: Arc::new(AtomicU64::new(100_000_000_000)),
            connected: Arc::default(),
        };
        Self::start(mac, path).await
    }

    async fn start(mac: FakeMac, rules: PathBuf) -> Self {
        // After a restart in a test, the firewall from before is still there.
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let socket = rules.with_extension(format!("{}.sock", COUNT.fetch_add(1, Ordering::Relaxed)));
        let usage = rules.with_extension("usage");
        let activity_listener = LocalListener::bind(&socket).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let firewall = Arc::new(Firewall::new(mac.clone(), RulesFile::new(&rules), &usage));
        tokio::spawn(firewall.clone().answer_requests(activity_listener));
        tokio::spawn(firewall.clone().watch());
        tokio::spawn(firewall.clone().watch_flows());
        tokio::spawn(firewall.clone().follow_app());
        tokio::spawn(firewall.clone().keep_blocklists());
        let system = mac.clone();
        tokio::spawn(firewall.clone().guard(listener, move |_| system.origin()));
        Self { mac, rules, socket, usage, address, firewall }
    }

    /// Another run of the firewall, with the files that this one leaves.
    async fn restart(&self) -> Self {
        Self::start(self.mac.clone(), self.rules.clone()).await
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.address).await.unwrap()
    }

    fn rules(&self) -> String {
        fs::read_to_string(&self.rules).unwrap()
    }

    /// Waits until the firewall has written these by itself. On a slow Mac, its next look can take more than a second.
    async fn wait_for_rules(&self, expected: &str) {
        for _ in 0..50 {
            if self.rules() == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(self.rules(), expected);
    }

    /// What pf counts from now on.
    fn set_flows(&self, flows: &[Flow]) {
        *self.mac.flows.lock().unwrap() = Some(flows.to_vec());
    }

    /// Until exactly the calls, games and older connections at these ports have to stop.
    async fn wait_for_stopped(&self, expected: &[u16]) {
        let stopped = self.firewall.stopped();
        let ports = || {
            let Stopped { flows, connections } = &*stopped.borrow();
            let flows = flows.values().flatten().map(|flow| flow.local);
            flows.chain(connections.iter().map(|older| older.local)).map(|end| end.port()).collect::<BTreeSet<_>>()
        };
        for _ in 0..30 {
            if ports().iter().eq(expected) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("expected {expected:?}, got {:?}", ports());
    }

    /// As when someone runs `doorman` with these words.
    async fn change(&self, words: &str) -> Result<String, String> {
        let (socket, words) = (self.socket.clone(), command_line::split(words).unwrap());
        let result = spawn_blocking(move || doorman::change(socket, &words)).await.unwrap();
        result.map_err(|problem| problem.to_string())
    }

    /// The same, when nobody approves it.
    async fn restrict(&self, words: &str) -> Result<(), String> {
        self.mac.says_no.store(true, Ordering::Relaxed);
        let result = self.change(words).await.map(drop);
        self.mac.says_no.store(false, Ordering::Relaxed);
        result
    }

    /// The texts of what someone had to approve since the last time.
    fn questions(&self) -> Vec<String> {
        self.mac.questions.lock().unwrap().drain(..).map(|(_, question)| question.text).collect()
    }

    async fn activity(&self) -> Activity {
        let socket = self.socket.clone();
        spawn_blocking(move || Activity::read(socket)).await.unwrap().unwrap()
    }

    async fn recent(&self) -> Vec<String> {
        self.activity().await.recent.iter().map(|recent| recent.rule.to_string()).collect()
    }

    async fn log(&self, days: u32) -> Vec<LoggedConnection> {
        self.log_of(Days::Last(days)).await
    }

    async fn log_of(&self, days: Days) -> Vec<LoggedConnection> {
        let socket = self.socket.clone();
        spawn_blocking(move || Log::read(socket, days).unwrap().collect()).await.unwrap()
    }

    /// Curl's data, today and this month, once the firewall has counted this much.
    async fn wait_for_usage(&self, today: u64, this_month: u64) {
        let mut last = None;
        for _ in 0..40 {
            last = self.activity().await.data.into_iter().next();
            if last.as_ref().is_some_and(|usage| (usage.today, usage.this_month) == (today, this_month)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("expected {today} and {this_month}, got {last:?}");
    }

    /// When the session began and curl's data in it, today and this month, once the firewall has counted this much.
    async fn wait_for_session(&self, start: Option<Moment>, [session, today, this_month]: [u64; 3]) {
        let expected = (start, Some([session, today, this_month]));
        let mut last = None;
        for _ in 0..40 {
            let Activity { session, data, .. } = self.activity().await;
            let curl = data.into_iter().next().map(|data| [data.this_session, data.today, data.this_month]);
            last = Some((session, curl));
            if last == Some(expected) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("expected {expected:?}, got {last:?}");
    }

    /// Whether a request for a page at this host gets through.
    async fn reaches(&self, host: &str) -> bool {
        let page = format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n");
        exchange(self.connect().await, page.as_bytes()).await.is_ok()
    }

    /// As an app that opens a connection before it needs it. Doorman waits a second for its first bytes.
    async fn exchange_late(&self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let app = self.connect().await;
        tokio::time::sleep(LATE).await;
        exchange(app, bytes).await
    }

    /// Whether curl gets through, with this signature.
    async fn passes(&self, signer: &str) -> bool {
        *self.mac.signer.lock().unwrap() = signer.parse().unwrap();
        exchange(self.connect().await, b"hello").await.is_ok()
    }

    /// What the firewall tells from now on.
    async fn news(&self) -> mpsc::UnboundedReceiver<News> {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let socket = self.socket.clone();
        std::thread::spawn(move || News::watch(socket, |news| drop(sender.send(news))));
        assert_eq!(receiver.recv().await, Some(News::Switched(true)), "it starts with that");
        receiver
    }

    async fn proxies(&self) -> String {
        let socket = self.socket.clone();
        spawn_blocking(move || Proxies::read(socket)).await.unwrap().unwrap()
    }

    /// Nothing if there is none.
    async fn icon(&self, host: &str) -> Vec<u8> {
        let (socket, site) = (self.socket.clone(), Site::of(&host.parse().unwrap()));
        spawn_blocking(move || site.icon(socket)).await.unwrap().unwrap_or_default()
    }

    async fn blocklists(&self) -> Vec<BlocklistStatus> {
        let socket = self.socket.clone();
        spawn_blocking(move || BlocklistStatus::read(socket)).await.unwrap().unwrap()
    }

    fn alerts(&self) -> usize {
        self.mac.log.lock().unwrap().iter().filter(|line| line.starts_with("asked")).count()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.rules);
        let _ = fs::remove_file(&self.socket);
        for file in ["blocklists", "ai-apps", "ai-changes", "off", "proxies"] {
            let _ = fs::remove_file(self.rules.with_extension(file));
        }
        for folder in ["lists", "profiles", "saved", "usage"] {
            let _ = fs::remove_dir_all(self.rules.with_extension(folder));
        }
    }
}

/// Answers each connection with everything it received, once the app has finished sending.
async fn echo_server() -> SocketAddr {
    echo(TcpListener::bind("127.0.0.1:0").await.unwrap())
}

fn echo(listener: TcpListener) -> SocketAddr {
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut received = Vec::new();
                stream.read_to_end(&mut received).await.unwrap();
                stream.write_all(&received).await.unwrap();
            });
        }
    });
    address
}

/// Sends everything back on its first connection, and refuses any other.
struct OneConnection {
    address: SocketAddr,
}

impl OneConnection {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            drop(listener);
            let mut received = Vec::new();
            stream.read_to_end(&mut received).await.unwrap();
            stream.write_all(&received).await.unwrap();
        });
        Self { address }
    }
}

/// Sends everything back, and remembers what has come on each connection, once that has ended.
struct Recorder {
    address: SocketAddr,
    connections: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Recorder {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (address, connections) = (listener.local_addr().unwrap(), Arc::<Mutex<Vec<_>>>::default());
        let all = connections.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let all = all.clone();
                tokio::spawn(async move {
                    let mut received = Vec::new();
                    stream.read_to_end(&mut received).await.unwrap();
                    all.lock().unwrap().push(received.clone());
                    stream.write_all(&received).await.unwrap();
                });
            }
        });
        Self { address, connections }
    }

    /// Without the connections on which nothing came.
    fn received(&self) -> Vec<Vec<u8>> {
        self.connections.lock().unwrap().iter().filter(|received| !received.is_empty()).cloned().collect()
    }
}

/// Answers at once, rather than when all is there.
async fn parrot() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut from, mut to) = stream.split();
                tokio::io::copy(&mut from, &mut to).await
            });
        }
    });
    address
}

async fn exchange(mut stream: TcpStream, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut received = Vec::new();
    stream.write_all(bytes).await?;
    stream.shutdown().await?;
    stream.read_to_end(&mut received).await?;
    Ok(received)
}

fn page(host: &str) -> Vec<u8> {
    format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
}

fn answer(action: Action, scope: Scope) -> Option<Answer> {
    Some(Answer { action, scope })
}

#[tokio::test]
async fn relays_an_allowed_connection_unchanged() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let sent: Vec<u8> = (0..8_000_000u32).map(|number| (number % 251) as u8).collect();
    assert!(exchange(setup.connect().await, &sent).await.unwrap() == sent);
}

/// On Windows, the network hands each connection over with its app. Nobody has to look for that.
#[tokio::test]
async fn takes_over_a_connection_with_its_app() {
    let server = echo_server().await;
    let setup = Setup::new("allow * *\nblock C:\\Program Files\\Tool\\tool.exe *\n", None, &[]).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let exchange_as = async |program: &str| {
        let (app, taken) = tokio::join!(TcpStream::connect(listener.local_addr().unwrap()), listener.accept());
        let (taken, app_end) = taken.unwrap();
        let program = program.parse().unwrap();
        let origin = Origin { app: program, started_by: String::new(), processes: Vec::new(), address: server };
        tokio::spawn(setup.firewall.clone().handle(taken, app_end, || Ok(Some(origin))));
        exchange(app.unwrap(), b"hello").await
    };
    assert_eq!(exchange_as(r"C:\Windows\System32\curl.exe").await.unwrap(), b"hello");
    assert!(exchange_as(r"C:\Program Files\Tool\tool.exe").await.is_err());
    let expected = [
        format!(r"block C:\Program Files\Tool\tool.exe {server}"),
        format!(r"allow C:\Windows\System32\curl.exe {server}"),
    ];
    assert_eq!(setup.recent().await, expected);
}

/// On Windows, what goes there doesn't come here.
#[tokio::test]
async fn says_what_has_to_happen_nearby() {
    let setup = Setup::new("allow * *\nblock /usr/bin/curl *\n", None, &[]).await;
    let programs = ["/usr/bin/curl", "/usr/bin/ssh"].map(|path| path.parse::<AppPath>().unwrap());
    let blocked = || {
        let rules = setup.firewall.direct_rules(&programs);
        rules.into_iter().flat_map(|rule| rule.programs.unwrap()).map(|app| app.to_string()).collect::<Vec<_>>()
    };
    let mut changes = setup.firewall.rule_changes();
    assert!(setup.firewall.restricts_direct());
    assert_eq!(blocked(), ["/usr/bin/curl"]);
    setup.change("block /usr/bin/ssh calls").await.unwrap();
    changes.changed().await.unwrap();
    assert_eq!(blocked(), ["/usr/bin/ssh", "/usr/bin/curl"]);
    setup.change("block /usr/bin/env calls").await.unwrap();
    assert!(blocked().contains(&"/usr/bin/env".to_string()), "it can start at any time");
    setup.change("off").await.unwrap();
    assert_eq!(blocked(), Vec::<String>::new());
    assert!(!setup.firewall.restricts_direct());

    let phone = "192.168.1.20:37145".parse().unwrap();
    setup.firewall.note_blocked(programs[1].clone(), phone, true);
    let line = setup.log(1).await.pop().unwrap();
    assert_eq!(
        (line.program, line.address, line.is_call, line.action),
        (programs[1].clone(), phone, true, Action::Block)
    );
    assert_eq!(setup.recent().await, ["block /usr/bin/ssh calls"]);
}

/// On Windows, every packet of a call comes here first. So a blocked app doesn't get out with a single one.
#[tokio::test]
async fn says_whether_a_call_may_begin() {
    let setup = Setup::new("allow * *\nblock /usr/bin/curl *\nblock /usr/bin/ssh 203.0.113.0/24\n", None, &[]).await;
    let may_begin = |app: &str, remote: &str| {
        let (local, remote) = ("10.255.77.1:50000".parse().unwrap(), remote.parse().unwrap());
        let flow = Flow { id: 0, interface: String::new(), local, remote, bytes: 0, counts: false };
        setup.firewall.allows_call(&app.parse().unwrap(), &flow)
    };
    assert!(!may_begin("/usr/bin/curl", "198.51.100.7:3478") && !may_begin("/usr/bin/ssh", "203.0.113.7:3478"));
    assert!(may_begin("/usr/bin/ssh", "198.51.100.7:3478") && may_begin("/bin/sh", "203.0.113.7:3478"));
    assert!(may_begin("/usr/bin/curl", "198.51.100.7:53"), "a search for a host is no call");
    let line = setup.log(2).await.pop().unwrap();
    assert_eq!((line.address.port(), line.is_call, line.action), (3478, true, Action::Block));
    assert_eq!(setup.recent().await.len(), 2, "only what was blocked");
    setup.change("off").await.unwrap();
    assert!(may_begin("/usr/bin/curl", "198.51.100.7:3478"));
}

/// On Windows, a plain connection of Doorman's own would come back to it.
#[tokio::test]
async fn leaves_every_connection_to_the_system() {
    let (server, (port, _)) = (echo_server().await, socks_proxy().await);
    let setup = Setup::new("allow * *\n", Some(server), &[]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_ok());
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work *").await.unwrap();
    assert!(exchange(setup.connect().await, b"hello").await.is_ok());
    let here = IpAddr::from(Ipv4Addr::LOCALHOST);
    let expected = [(Some(here), server), (None, SocketAddr::new(here, port))];
    assert_eq!(*setup.mac.connected.lock().unwrap(), expected, "a proxy is reached the usual way");
}

#[tokio::test]
async fn resets_a_blocked_connection_and_never_contacts_the_server() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("block * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    assert_eq!(app.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert!(timeout(Duration::from_millis(200), server.accept()).await.is_err());
}

#[tokio::test]
async fn lets_the_server_speak_first() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    let (mut stream, _) = server.accept().await.unwrap();
    stream.write_all(b"220 ready").await.unwrap();
    let mut greeting = [0; 9];
    app.read_exact(&mut greeting).await.unwrap();
    assert_eq!(&greeting, b"220 ready");
}

/// A normal end would look like an empty answer.
#[tokio::test]
async fn a_silent_app_hears_that_its_server_breaks_off() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    let (stream, _) = server.accept().await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await; // Doorman has to be connected
    stream.set_zero_linger().unwrap();
    drop(stream);
    assert_eq!(app.read(&mut [0]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
}

#[tokio::test]
async fn decides_by_the_host_the_app_asks_for() {
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(echo_server().await), &[]).await;
    let page = b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
    assert_eq!(exchange(setup.connect().await, page).await.unwrap(), page);
    assert!(exchange(setup.connect().await, b"GET / HTTP/1.1\r\nHost: x.ads.com\r\n\r\n").await.is_err());
    let log = setup.mac.log.lock().unwrap().clone();
    let port = setup.mac.server.unwrap().port();
    assert_eq!(
        log,
        [format!("allow /usr/bin/curl example.com:{port}"), format!("block /usr/bin/curl x.ads.com:{port}")]
    );
}

/// Browsers open connections before they need them.
#[tokio::test]
async fn an_app_can_name_its_host_late() {
    let server = Recorder::new().await;
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(server.address), &[]).await;
    let (allowed, blocked) = (page("example.com"), page("x.ads.com"));
    let (allowed, blocked) = tokio::join!(setup.exchange_late(&allowed), setup.exchange_late(&blocked));
    assert_eq!(allowed.unwrap(), page("example.com"));
    assert_eq!(blocked.unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert_eq!(server.received(), [page("example.com")], "nothing of the blocked page has left this Mac");
    let log = setup.log(1).await;
    let line = |action| log.iter().find(|line| line.action == action).unwrap();
    let (allowed, blocked) = (line(Action::Allow), line(Action::Block));
    assert_eq!(allowed.url().unwrap(), format!("http://example.com:{}/", server.address.port()));
    let length = page("example.com").len() as u64;
    assert_eq!((allowed.sent, allowed.received), (length, length));
    assert_eq!(blocked.host.as_ref().unwrap().as_str(), "x.ads.com");
    assert_eq!(log.len(), 2, "{log:?}");
}

/// Everything that depends on the site works as if the app had named it at once.
#[tokio::test]
async fn a_late_name_counts_as_much_as_one_in_time() {
    let rules = "allow * *\nslow * *.video.com to 1.6 Mbit/s\nlimit site:big.com 1 KB a day\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    setup.import("ads.com\nhttp://news.com/ads/*\n").await;
    let (listed, advertisement) = (page("ads.com"), b"GET /ads/1 HTTP/1.1\r\nHost: news.com\r\n\r\n");
    let big = [page("big.com"), vec![7; 2_000]].concat();
    let (listed, advertisement, big) =
        tokio::join!(setup.exchange_late(&listed), setup.exchange_late(advertisement), setup.exchange_late(&big));
    assert!(listed.is_err() && advertisement.is_err() && big.is_ok());

    let video = [page("a.video.com"), vec![7; 200_000]].concat();
    let app = setup.connect().await;
    tokio::time::sleep(LATE).await;
    let start = Instant::now();
    assert!(exchange(app, &video).await.unwrap() == video, "nothing gets lost");
    let elapsed = start.elapsed().as_secs_f64();
    assert!(elapsed > 1.5, "400 KB at 200 KB/s took {elapsed} s");

    let big = setup.exchange_late(&page("big.com")).await;
    assert!(big.is_err(), "the site is over its limit");
}

#[tokio::test]
async fn someone_is_asked_about_a_late_name() {
    let answers = [answer(Action::Allow, Scope::Now), answer(Action::Block, Scope::Host)];
    let setup = Setup::new("", Some(echo_server().await), &answers).await;
    assert!(setup.exchange_late(&page("example.com")).await.is_err());
    assert_eq!((setup.alerts(), setup.rules().as_str()), (2, "block /usr/bin/curl example.com\n"));
}

/// Nobody can answer before that has come.
#[tokio::test]
async fn an_app_can_take_a_break_before_it_names_its_host() {
    let server = Recorder::new().await;
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(server.address), &[]).await;
    let in_two_parts = async |host: &str| {
        let (page, mut app) = (page(host), setup.connect().await);
        let (begin, rest) = page.split_at(20);
        app.write_all(begin).await.unwrap();
        tokio::time::sleep(LATE).await;
        exchange(app, rest).await
    };
    let (allowed, blocked) = tokio::join!(in_two_parts("example.com"), in_two_parts("x.ads.com"));
    assert!(allowed.unwrap().starts_with(b"GET") && blocked.is_err());
    assert_eq!(server.received(), [page("example.com")]);
}

/// Such as a device that wants to hear `GET`, and nothing else.
#[tokio::test]
async fn what_only_looks_like_a_page_gets_through() {
    let setup = Setup::new("allow * *\n", Some(parrot().await), &[]).await;
    let mut answers = Vec::new();
    for begin in ["GET", "GET key\n", "\u{16}device"] {
        let mut app = setup.connect().await;
        app.write_all(begin.as_bytes()).await.unwrap();
        let mut answer = vec![0; begin.len()];
        timeout(Duration::from_secs(3), app.read_exact(&mut answer)).await.expect(begin).unwrap();
        answers.push(String::from_utf8(answer).unwrap());
    }
    assert_eq!(answers, ["GET", "GET key\n", "\u{16}device"]);
}

/// Such as an upload with FTP, or what someone types into `nc`. Many such servers take only one connection.
#[tokio::test]
async fn a_late_app_keeps_its_connection() {
    let setup = |server: SocketAddr| Setup::new("allow * *\n", Some(server), &[]);
    let (one, two) = (OneConnection::new().await, OneConnection::new().await);
    let (without_name, with_name) = (setup(one.address).await, setup(two.address).await);
    let page = page("example.com");
    let (hello, received) = tokio::join!(without_name.exchange_late(b"hello"), with_name.exchange_late(&page));
    assert_eq!((hello.unwrap(), received.unwrap()), (b"hello".to_vec(), page));
    for (setup, host) in [(without_name, None), (with_name, Some("example.com"))] {
        let log = setup.log(1).await;
        let lines: Vec<_> = log.iter().map(|line| (line.host.as_ref().map(|host| host.as_str()), line.sent)).collect();
        assert_eq!(lines.len(), 1, "one connection, and one line about it: {lines:?}");
        assert!(lines[0].0 == host && lines[0].1 > 0, "{lines:?}");
    }
}

/// One connection to the server is enough for that.
#[tokio::test]
async fn an_app_can_leave_without_a_word() {
    let server = Recorder::new().await;
    let setup = Setup::new("allow * *\n", Some(server.address), &[]).await;
    assert_eq!(setup.exchange_late(b"").await.unwrap(), b"");
    assert_eq!(*server.connections.lock().unwrap(), [b""]);
}

/// As many do after a while. An app doesn't always notice before it speaks.
#[tokio::test]
async fn a_late_name_counts_although_the_server_has_left() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(server.local_addr().unwrap()), &[]).await;
    for host in ["example.com", "x.ads.com"] {
        let mut app = setup.connect().await;
        let (mut stream, _) = server.accept().await.unwrap();
        stream.shutdown().await.unwrap();
        assert_eq!(app.read(&mut [0]).await.unwrap(), 0, "the app hears that at once");
        app.write_all(&page(host)).await.unwrap();
        app.shutdown().await.unwrap();
        let mut received = Vec::new();
        stream.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, if host == "example.com" { page(host) } else { Vec::new() });
    }
}

#[tokio::test]
async fn lists_the_latest_connections_and_what_happened_to_them() {
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(echo_server().await), &[]).await;
    assert!(setup.recent().await.is_empty());
    for host in ["example.com", "x.ads.com", "example.com"] {
        let _ = exchange(setup.connect().await, format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).await;
    }
    let port = setup.mac.server.unwrap().port();
    let [allowed, blocked] = ["allow /usr/bin/curl example.com", "block /usr/bin/curl x.ads.com"];
    assert_eq!(setup.recent().await, [format!("{allowed}:{port}"), format!("{blocked}:{port}")]);

    fs::write(&setup.rules, "block * *\n").unwrap();
    assert!(exchange(setup.connect().await, b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n").await.is_err());
    let recent = setup.recent().await;
    assert_eq!(recent, [format!("block /usr/bin/curl example.com:{port}"), format!("{blocked}:{port}")]);
}

#[tokio::test]
async fn the_list_of_connections_stays_short() {
    let setup = Setup::new("block * *\n", Some(echo_server().await), &[]).await;
    for number in 1..=210 {
        let request = format!("GET / HTTP/1.1\r\nHost: {number}.example.com\r\n\r\n");
        assert!(exchange(setup.connect().await, request.as_bytes()).await.is_err());
    }
    let recent = setup.recent().await;
    assert_eq!(recent.len(), 200);
    assert!(recent[0].contains(" 210.example.com:") && recent[199].contains(" 11.example.com:"), "{recent:?}");
}

#[tokio::test]
async fn asks_once_and_remembers_the_answer() {
    let server = Some(echo_server().await);
    let setup = Setup::new("# mine\n", server, &[answer(Action::Allow, Scope::Host)]).await;
    for _ in 0..2 {
        assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
    }
    assert_eq!(setup.alerts(), 1);
    assert_eq!(setup.rules(), "# mine\nallow /usr/bin/curl 127.0.0.1\n");
}

/// Such as with the command in Terminal, when nobody is at the screen.
#[tokio::test]
async fn a_rule_answers_an_open_alert() {
    for (rule, is_allowed) in [("allow /usr/bin/curl *\n", true), ("block * *\n", false)] {
        let setup = Setup::new("", Some(echo_server().await), &[]).await;
        let app = setup.connect().await;
        let request = tokio::spawn(async move { exchange(app, b"hello").await });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let questions: Vec<String> = setup.activity().await.questions.iter().map(ToString::to_string).collect();
        assert_eq!(questions, ["allow /usr/bin/curl 127.0.0.1"]);
        assert!(!request.is_finished());
        fs::write(&setup.rules, rule).unwrap();
        assert_eq!(request.await.unwrap().is_ok(), is_allowed, "{rule}");
        assert_eq!((setup.alerts(), setup.activity().await.questions.len()), (1, 0));
    }
}

#[tokio::test]
async fn an_alert_and_the_list_say_what_started_an_app() {
    let setup = Setup::new("", Some(echo_server().await), &[answer(Action::Allow, Scope::Now)]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    let port = setup.mac.server.unwrap().port();
    let asked = format!("asked about {port}, started by /bin/zsh, signed by Apple");
    assert!(setup.mac.log.lock().unwrap().contains(&asked));
    assert_eq!(setup.activity().await.recent[0].started_by, "/bin/zsh");
}

#[tokio::test]
async fn an_answer_can_cover_everything_the_app_does() {
    let setup = Setup::new("", Some(echo_server().await), &[answer(Action::Block, Scope::Everything)]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert_eq!(setup.rules(), "block /usr/bin/curl *\n");
}

/// A browser opens several connections to a host at once.
/// The time is 12:00.
#[tokio::test]
async fn an_answer_can_last_for_an_hour() {
    let setup =
        Setup::new("block * *.ads.com\n", Some(echo_server().await), &[answer(Action::Allow, Scope::Hour)]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    let rule = "allow /usr/bin/curl * until 2027-01-31 13:00\n";
    assert_eq!(setup.rules(), format!("block * *.ads.com\n{rule}"));
    *setup.mac.now.lock().unwrap() = Moment { hour: 12, minute: 59, ..on(LAST_OF_JANUARY) };
    exchange(setup.connect().await, b"hello").await.unwrap();
    assert_eq!(setup.alerts(), 1);
}

#[tokio::test]
async fn an_answer_can_last_until_the_app_quits() {
    let setup = Setup::new("block * *\n", None, &[]).await;
    let allow_until_quit = "block * *\nallow /usr/bin/curl * until quit\n";
    setup.mac.is_running.store(true, Ordering::Relaxed);
    fs::write(&setup.rules, allow_until_quit).unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(setup.rules(), allow_until_quit);
    setup.mac.is_running.store(false, Ordering::Relaxed);
    setup.wait_for_rules("block * *\n").await;
}

#[tokio::test]
async fn a_rule_that_ends_ends_open_connections_too() {
    let rules = "block * *\nallow /usr/bin/curl * until 2027-01-31 13:00\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    *setup.mac.now.lock().unwrap() = Moment { hour: 13, ..on(LAST_OF_JANUARY) };
    assert!(exchange(setup.connect().await, b"hello").await.is_err(), "at once");
    assert_eq!(app.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert_eq!(setup.rules(), "block * *\n", "it is gone");
}

const DROPBOX: &str = "Dropbox, Inc. (G7HH3F8CAK)";
const UNSIGNED: &str = "unverified (unsigned)";

/// Another program may have taken the app's place.
#[tokio::test]
async fn asks_when_somebody_else_has_signed_an_app_with_a_rule() {
    let answers = [answer(Action::Block, Scope::Now), None, answer(Action::Allow, Scope::Now)];
    let setup = Setup::new("block * *\nallow /usr/bin/curl *\n", Some(echo_server().await), &answers).await;
    assert!(setup.passes(DROPBOX).await && setup.passes("Dropbox (G7HH3F8CAK)").await && setup.alerts() == 0);
    assert!(!setup.passes(UNSIGNED).await);
    let asked = format!("asked about /usr/bin/curl, signed by {UNSIGNED} instead of {DROPBOX}");
    assert_eq!(setup.mac.log.lock().unwrap().iter().filter(|line| **line == asked).count(), 1);
    assert!(!setup.passes(UNSIGNED).await && setup.alerts() == 1, "it remembers the answer");
    assert!(setup.passes(DROPBOX).await && setup.alerts() == 1);

    assert!(!setup.passes("Mallory (0123456789)").await && setup.alerts() == 2);
    assert!(setup.passes("Mallory (0123456789)").await && setup.alerts() == 3, "nobody had answered");
    let setup = setup.restart().await;
    assert!(setup.passes("Mallory (0123456789)").await && setup.passes(DROPBOX).await && setup.alerts() == 3);
}

/// Many programs have no signature.
#[tokio::test]
async fn an_app_may_become_signed() {
    let setup = Setup::new("block * *\nallow /usr/bin/curl *\n", Some(echo_server().await), &[]).await;
    assert!(setup.passes(UNSIGNED).await && setup.passes(DROPBOX).await && setup.passes(UNSIGNED).await);
    assert_eq!(setup.alerts(), 0);
}

/// A check that macOS couldn't finish says nothing about the app. But it is no proof either, and a program could make that
/// happen to use the rules of another one.
#[tokio::test]
async fn a_failed_check_is_no_other_signer() {
    let unclear = "unverified (unavailable file -67068)";
    let answers = [None, answer(Action::Allow, Scope::Now), answer(Action::Allow, Scope::Now), None];
    let setup = Setup::new("block * *\nallow /usr/bin/curl *\n", Some(echo_server().await), &answers).await;
    assert!(setup.passes(unclear).await && setup.alerts() == 0, "Doorman doesn't know the app yet");
    assert!(setup.passes(DROPBOX).await && setup.alerts() == 0);
    assert!(!setup.passes(unclear).await && setup.alerts() == 1, "nobody has answered");
    assert!(setup.passes(DROPBOX).await && setup.alerts() == 1, "the next check has another chance");
    assert!(setup.passes(unclear).await && setup.alerts() == 2);
    assert!(setup.passes("unverified (unavailable program -67048)").await && setup.alerts() == 2, "now it may go on");
    assert_eq!(
        setup.questions(),
        [format!(
            "let curl (/usr/bin/curl) go on with its rules until Doorman starts again, although {OS} can’t check it"
        )]
    );
    let setup = setup.restart().await;
    assert!(setup.passes(DROPBOX).await && setup.alerts() == 2);
    assert!(setup.passes(unclear).await && setup.alerts() == 3, "that isn't for good");
    assert!(!setup.passes("Mallory (0123456789)").await && setup.alerts() == 4, "nor for anybody else");
}

/// Versions before 0.7.3 have called all of these nobody, and people have accepted that.
#[tokio::test]
async fn an_old_result_accepts_nothing_new() {
    let setup = Setup::new("block * *\nallow /usr/bin/curl *\n", Some(echo_server().await), &[None]).await;
    fs::create_dir_all(&setup.usage).unwrap();
    fs::write(setup.usage.join("signers"), format!("/usr/bin/curl\t{DROPBOX}\n/usr/bin/curl\tnobody\n")).unwrap();
    let setup = setup.restart().await;
    assert!(setup.passes(DROPBOX).await && setup.alerts() == 0);
    assert!(!setup.passes("unverified (ad hoc)").await && setup.alerts() == 1);
}

#[tokio::test]
async fn rules_for_many_apps_take_any_signer() {
    for rule in ["allow * *", "allow /usr *", "allow * *:443\nallow /usr/bin *"] {
        let setup = Setup::new(&format!("{rule}\n"), Some(echo_server().await), &[]).await;
        assert!(setup.passes(DROPBOX).await && setup.passes(UNSIGNED).await, "{rule}");
    }
}

/// macOS sometimes takes many seconds for that, and the app would give up.
#[tokio::test]
async fn an_app_connects_while_macos_checks_its_signature() {
    for rules in ["allow * *\n", "block * *\nallow /usr/bin *\n"] {
        let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
        setup.mac.checks_signature.store(true, Ordering::Relaxed);
        let reply = timeout(Duration::from_secs(5), exchange(setup.connect().await, b"hello")).await;
        setup.mac.checks_signature.store(false, Ordering::Relaxed); // or the test would never end
        assert_eq!(reply.expect("the app has to wait").unwrap(), b"hello", "{rules}");
        assert_eq!(setup.log(1).await[0].signer, None);
        assert!(setup.passes(DROPBOX).await);
        assert_eq!(setup.log(1).await[1].signer, Some(DROPBOX.parse().unwrap()));
    }

    let setup = Setup::new("allow * *\nblock /usr/bin/curl *\n", Some(echo_server().await), &[]).await;
    setup.mac.checks_signature.store(true, Ordering::Relaxed);
    let reply = timeout(Duration::from_secs(5), exchange(setup.connect().await, b"hello")).await;
    setup.mac.checks_signature.store(false, Ordering::Relaxed);
    assert!(reply.expect("a blocked app gives up at once, whoever has signed it").is_err());
}

/// Another program may have taken its place.
#[tokio::test]
async fn an_app_with_a_rule_of_its_own_waits_for_its_signature() {
    let setup = Setup::new("block * *\nallow /usr/bin/curl *\n", Some(echo_server().await), &[]).await;
    setup.mac.checks_signature.store(true, Ordering::Relaxed);
    let mut reply = pin!(exchange(setup.connect().await, b"hello"));
    let early = timeout(Duration::from_secs(3), &mut reply).await;
    setup.mac.checks_signature.store(false, Ordering::Relaxed);
    assert!(early.is_err(), "{early:?}");
    assert_eq!(reply.await.unwrap(), b"hello");

    assert!(!setup.passes("unverified (quit)").await && setup.alerts() == 0, "then nobody waits for an answer");
    assert_eq!(setup.log(1).await.last().unwrap().signer, Some(Unverified::Quit.into()));
}

#[tokio::test]
async fn one_answer_covers_every_connection_that_waits_for_it() {
    let answers = [answer(Action::Allow, Scope::Now), None];
    let setup = Setup::new("", Some(echo_server().await), &answers).await;
    let (first, second, third) = tokio::join!(setup.connect(), setup.connect(), setup.connect());
    let (first, second, third) = tokio::join!(exchange(first, b"1"), exchange(second, b"2"), exchange(third, b"3"));
    assert_eq!((first.unwrap(), second.unwrap(), third.unwrap()), (b"1".to_vec(), b"2".to_vec(), b"3".to_vec()));
    assert_eq!((setup.alerts(), setup.rules().as_str()), (1, ""));
    assert!(exchange(setup.connect().await, b"4").await.is_err(), "a later connection asks again");
    assert_eq!(setup.alerts(), 2);
}

#[tokio::test]
async fn an_answer_also_settles_the_questions_behind_it() {
    let setup = Setup::new("", Some(echo_server().await), &[answer(Action::Allow, Scope::Everything)]).await;
    let requests: [&[u8]; 2] = [b"GET / HTTP/1.1\r\nHost: a.com\r\n\r\n", b"GET / HTTP/1.1\r\nHost: b.com\r\n\r\n"];
    let (first, second) = tokio::join!(setup.connect(), setup.connect());
    let (first, second) = tokio::join!(exchange(first, requests[0]), exchange(second, requests[1]));
    assert_eq!((first.unwrap().as_slice(), second.unwrap().as_slice()), (requests[0], requests[1]));
    assert_eq!(setup.alerts(), 1);
}

#[tokio::test]
async fn no_answer_blocks_only_this_time() {
    let setup = Setup::new("", Some(echo_server().await), &[None]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert_eq!(setup.rules(), "");
}

#[tokio::test]
async fn a_mistake_in_the_file_keeps_the_last_good_rules() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    fs::write(&setup.rules, "alow * *\n").unwrap();
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
    assert!(setup.mac.log.lock().unwrap().iter().any(|line| line.contains("line 1: expected")));
}

/// Someone who switches to a stricter profile doesn't want a download to go on.
#[tokio::test]
async fn a_change_ends_the_open_connections_that_it_blocks() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut apps = [setup.connect().await, setup.connect().await];
    for (app, host) in apps.iter_mut().zip(["example.com", "x.ads.com"]) {
        app.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await; // until both are open
    fs::write(&setup.rules, "allow * *\nblock * *.ads.com\n").unwrap();
    let [mut allowed, mut blocked] = apps;
    let end = timeout(Duration::from_secs(3), blocked.read(&mut [0; 8])).await;
    assert_eq!(end.expect("it ends").unwrap_err().kind(), ErrorKind::ConnectionReset);
    allowed.shutdown().await.unwrap();
    assert!(allowed.read(&mut [0; 8]).await.unwrap() > 0, "the other one goes on");
    let port = setup.mac.server.unwrap().port();
    assert_eq!(setup.recent().await[0], format!("block /usr/bin/curl x.ads.com:{port}"));
}

/// A dot blinks while an app keeps trying, also if it waits a few seconds between two tries.
#[tokio::test]
async fn a_connection_is_new_for_ten_seconds() {
    let setup = Setup::new("allow * *\nblock * x.ads.com\n", Some(echo_server().await), &[]).await;
    let is_new = async || setup.activity().await.recent.iter().map(|recent| recent.is_new).collect::<Vec<_>>();
    let at = |second| Moment { second, ..on(LAST_OF_JANUARY) };
    *setup.mac.now.lock().unwrap() = at(10);
    setup.reaches("example.com").await;
    *setup.mac.now.lock().unwrap() = at(12);
    setup.reaches("x.ads.com").await;
    assert_eq!(is_new().await, [true, true]);
    *setup.mac.now.lock().unwrap() = at(22);
    assert_eq!(is_new().await, [true, false]);
    setup.reaches("x.ads.com").await;
    *setup.mac.now.lock().unwrap() = at(32);
    assert_eq!(is_new().await, [true, false], "each try counts");
    *setup.mac.now.lock().unwrap() = at(33);
    assert_eq!(is_new().await, [false, false]);
}

/// Never answers, like an address behind a broken route, because the queue in front of it is full.
struct SilentServer {
    address: SocketAddr,
    _queue: (TcpListener, Vec<std::net::TcpStream>),
}

impl SilentServer {
    fn new() -> Self {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let server = socket.listen(1).unwrap();
        let address = server.local_addr().unwrap();
        let connect = || std::net::TcpStream::connect_timeout(&address, Duration::from_millis(200)).ok();
        let queue = std::iter::from_fn(connect).take(100).collect();
        Self { address, _queue: (server, queue) }
    }
}

/// At the same port of another address of this computer. macOS has only one for IPv4.
async fn listen_beside(port: u16) -> TcpListener {
    for address in [IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::from([127, 0, 0, 2])] {
        if let Ok(listener) = TcpListener::bind((address, port)).await {
            return listener;
        }
    }
    panic!("this computer has no other address");
}

async fn echo_server_beside(port: u16) -> SocketAddr {
    echo(listen_beside(port).await)
}

/// Where nobody answers. It has the port, so that no other test gets it.
struct Unused(TcpSocket);

impl Unused {
    fn new() -> Self {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        Self(socket)
    }

    fn address(&self) -> SocketAddr {
        self.0.local_addr().unwrap()
    }
}

/// macOS has told the app that it is connected before Doorman has reached the server. So the app can't notice that an
/// address doesn't answer, such as when only IPv6 works, and doesn't try another one.
#[tokio::test]
async fn an_address_that_does_not_answer_gives_way_to_another_one_of_the_host() {
    let silent = SilentServer::new();
    let unused = Unused::new();
    for address in [silent.address, unused.address()] {
        let setup = Setup::new("allow * *\n", Some(address), &[]).await;
        let other = echo_server_beside(address.port()).await;
        *setup.mac.addresses.lock().unwrap() = vec![address.ip(), other.ip()];
        let start = Instant::now();
        assert!(setup.reaches("example.com").await, "{address}");
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert_eq!(setup.log(1).await[0].address, other, "the log says where the data went");
    }
}

#[tokio::test]
async fn an_app_keeps_an_address_that_it_has_from_elsewhere() {
    let unused = Unused::new();
    let address = unused.address();
    let other = echo_server_beside(address.port()).await;
    let setup = Setup::new("allow * *\n", Some(address), &[]).await;
    *setup.mac.addresses.lock().unwrap() = vec![other.ip()];
    assert!(!setup.reaches("example.com").await, "someone tests this server, for example");
    *setup.mac.addresses.lock().unwrap() = vec![address.ip(), other.ip()];
    assert!(setup.reaches("example.com").await);
    assert!(exchange(setup.connect().await, b"hello").await.is_err(), "nobody knows which host that is");
}

/// With a VPN for IPv4 only, IPv6 would lead past it.
#[tokio::test]
async fn an_app_stays_on_its_network() {
    let unused = Unused::new();
    let address = unused.address();
    let Ok(listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, address.port())).await else { return };
    let other = echo(listener);
    let setup = Setup::new("allow * *\n", Some(address), &[]).await;
    *setup.mac.addresses.lock().unwrap() = vec![address.ip(), other.ip()];
    setup.mac.interfaces.lock().unwrap().insert(address.ip(), "utun4".into());
    assert!(!setup.reaches("example.com").await);
    setup.mac.interfaces.lock().unwrap().clear();
    assert!(setup.reaches("example.com").await);
}

#[tokio::test]
async fn rules_apply_to_the_other_address_too() {
    let unused = Unused::new();
    let address = unused.address();
    let other = echo_server_beside(address.port()).await;
    let setup = Setup::new(&format!("allow * *\nblock * {}\n", other.ip()), Some(address), &[]).await;
    *setup.mac.addresses.lock().unwrap() = vec![address.ip(), other.ip()];
    assert!(!setup.reaches("example.com").await);
}

/// Without Doorman's own limit, that can take more than a minute.
#[tokio::test]
async fn an_app_hears_soon_that_nothing_answers() {
    let silent = SilentServer::new();
    let setup = Setup::new("allow * *\n", Some(silent.address), &[]).await;
    let start = Instant::now();
    let error = exchange(setup.connect().await, b"hello").await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionReset, "a normal close would look like an empty answer");
    assert!(start.elapsed() < Duration::from_secs(25), "{:?}", start.elapsed());
}

/// Players open several connections, so the limit is for all of them together.
#[tokio::test]
async fn a_speed_limit_is_for_a_site() {
    let setup = Setup::new("allow * *\nslow * *.video.com to 1.6 Mbit/s\n", Some(echo_server().await), &[]).await;
    let page = |host: &str| [format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes(), vec![7; 50_000]].concat();
    let (page_a, page_b) = (page("a.video.com"), page("b.video.com"));
    let start = Instant::now();
    let (one, two) = (setup.connect().await, setup.connect().await);
    let (one, two) = tokio::join!(exchange(one, &page_a), exchange(two, &page_b));
    assert!(one.unwrap() == page_a && two.unwrap() == page_b, "nothing gets lost");
    let elapsed = start.elapsed().as_secs_f64();
    assert!((0.9..1.6).contains(&elapsed), "200 KB at 200 KB/s took {elapsed} s");

    let start = Instant::now();
    exchange(setup.connect().await, &page("example.com")).await.unwrap();
    assert!(start.elapsed() < Duration::from_millis(300), "other sites are as fast as ever");
}

/// Then each portion of the data passes too late, and the next ones have to make up for it. Other tests take their time from the
/// processor too, so one of three attempts has to be fast enough.
#[tokio::test]
async fn a_speed_limit_is_no_lower_on_a_busy_mac() {
    let setup = Setup::new("allow * *\nslow * *.video.com to 1.6 Mbit/s\n", Some(echo_server().await), &[]).await;
    let busy = tokio::spawn(async {
        loop {
            std::thread::sleep(Duration::from_millis(60)); // nothing else can run
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let page = [b"GET / HTTP/1.1\r\nHost: a.video.com\r\n\r\n".to_vec(), vec![7; 150_000]].concat();
    let mut times = Vec::new();
    while times.len() < 3 && !times.iter().any(|time| *time < 1.9) {
        let start = Instant::now();
        exchange(setup.connect().await, &page).await.unwrap();
        times.push(start.elapsed().as_secs_f64());
    }
    busy.abort();
    let is_right = times.iter().all(|time| *time > 1.2) && times.iter().any(|time| *time < 1.9);
    assert!(is_right, "300 KB at 200 KB/s took {times:?} s");
}

#[tokio::test]
async fn all_connections_of_an_app_share_its_speed() {
    let rules = "allow * *\nslow /usr/bin/curl * to 1.6 Mbit/s\nslow * *.video.com to 50 Mbit/s\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let page = |host: &str| [format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes(), vec![7; 50_000]].concat();
    let (page_a, page_b) = (page("a.video.com"), page("example.com"));
    let start = Instant::now();
    let (one, two) = (setup.connect().await, setup.connect().await);
    let (one, two) = tokio::join!(exchange(one, &page_a), exchange(two, &page_b));
    assert!(one.unwrap() == page_a && two.unwrap() == page_b, "nothing gets lost");
    let elapsed = start.elapsed().as_secs_f64();
    assert!((0.9..1.6).contains(&elapsed), "200 KB at 200 KB/s took {elapsed} s");
}

/// The others stay, and apply again once the site is allowed.
#[tokio::test]
async fn a_block_counts_more_than_a_speed_and_a_data_limit_for_the_same_site() {
    let limits = "slow * site:example.com to 1.6 Mbit/s\nlimit site:example.com 60 KB a day\n";
    let setup = Setup::new(&format!("block * site:example.com\n{limits}"), Some(echo_server().await), &[]).await;
    assert!(!setup.reaches("www.example.com").await);
    fs::write(&setup.rules, format!("allow * site:example.com\n{limits}")).unwrap();
    let request = b"GET / HTTP/1.1\r\nHost: www.example.com\r\n\r\n";
    let page = [request.as_slice(), &vec![7; 50_000]].concat();
    let start = Instant::now();
    assert!(exchange(setup.connect().await, &page).await.unwrap() == page, "nothing gets lost");
    let elapsed = start.elapsed().as_secs_f64();
    assert!((0.4..1.0).contains(&elapsed), "100 KB at 200 KB/s took {elapsed} s");
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("www.example.com").await, "it has used more than 60 KB");
}

#[tokio::test]
async fn a_change_of_the_speed_applies_to_open_connections() {
    let rules = "allow * *\n";
    let setup = Setup::new(&format!("{rules}slow * * to 0.1 Mbit/s\n"), Some(echo_server().await), &[]).await;
    let start = Instant::now();
    let app = setup.connect().await;
    let sending = tokio::spawn(async move { exchange(app, &[7; 200_000]).await }); // would take half a minute
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!sending.is_finished());
    fs::write(&setup.rules, rules).unwrap();
    assert_eq!(sending.await.unwrap().unwrap().len(), 200_000);
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

impl Setup {
    /// Uses no profile, or one again. Returns once the firewall knows it, which then sends or no longer sends new
    /// connections here.
    async fn switch(&self, is_on: bool) {
        let (profiles, mut state) = (Profiles::new(&self.rules), self.firewall.switch());
        if is_on { profiles.switch_on() } else { profiles.switch_off() }.unwrap();
        timeout(Duration::from_secs(3), state.wait_for(|state| *state == is_on)).await.unwrap().unwrap();
    }
}

/// On Windows, such as while a VPN shuts Doorman out. The menu gets to know it at once, or when it starts later.
#[tokio::test]
async fn tells_when_it_can_do_less() {
    let setup = Setup::new("allow * *", None, &[]).await;
    let mut news = setup.news().await;
    let less = Protection::OnlyApps(Obstacle::Program("Mullvad VPN".to_string()));
    setup.firewall.note_protection(less.clone());
    setup.firewall.note_protection(less.clone());
    assert_eq!(news.recv().await, Some(News::Protection(less.clone())));
    assert_eq!(setup.activity().await.protection, less);
    setup.firewall.note_protection(Protection::Everything);
    assert_eq!(news.recv().await, Some(News::Protection(Protection::Everything)), "it has said the first only once");
    assert_eq!(setup.activity().await.protection, Protection::Everything);
}

#[tokio::test]
async fn nothing_applies_while_doorman_is_off() {
    let rules = "block * *\nallow /usr/bin/curl *\nblock * ads.com\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    *setup.mac.blocklist.lock().unwrap() = Some(("tracker.com\n".to_string(), 1));
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(setup.passes("Apple").await && !setup.reaches("ads.com").await && !setup.reaches("tracker.com").await);
    let mut news = setup.news().await;
    setup.switch(false).await;
    assert_eq!(news.recv().await, Some(News::Switched(false)));
    assert!(setup.reaches("ads.com").await && setup.reaches("tracker.com").await);
    assert!(setup.passes(UNSIGNED).await, "nor does it ask whether somebody else may use the rules of an app");
    setup.switch(true).await;
    assert_eq!(news.recv().await, Some(News::Switched(true)));
    assert!(!setup.reaches("ads.com").await && !setup.reaches("tracker.com").await);
}

#[tokio::test]
async fn switching_doorman_off_frees_what_is_slow_or_waits() {
    let setup = Setup::new("allow * *:1\nslow * * to 0.1 Mbit/s\n", Some(echo_server().await), &[]).await;
    let waiting = setup.connect().await;
    let waiting = tokio::spawn(async move { exchange(waiting, &[7; 200_000]).await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!waiting.is_finished() && setup.alerts() == 1, "it asks about this one");
    setup.switch(false).await;
    let start = Instant::now();
    assert_eq!(waiting.await.unwrap().unwrap().len(), 200_000);
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());

    fs::write(&setup.rules, "allow * *\nslow * * to 0.1 Mbit/s\n").unwrap();
    setup.switch(true).await;
    let slow = setup.connect().await;
    let slow = tokio::spawn(async move { exchange(slow, &[7; 200_000]).await }); // would take half a minute
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!slow.is_finished());
    setup.switch(false).await;
    let start = Instant::now();
    assert_eq!(slow.await.unwrap().unwrap().len(), 200_000);
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
}

/// Nor does it block what downloads too fast.
#[tokio::test]
async fn a_limit_does_not_apply_while_doorman_is_off() {
    let rules = "allow * *\npause * * above 0.1 Mbit/s over 5 s for 1 h\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let limit = "1 KB for 1 h".parse::<NewLimit>().unwrap().starting(*setup.mac.now.lock().unwrap());
    setup.switch(false).await;
    exchange(setup.connect().await, &vec![7; 1_000_000]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(setup.rules(), rules, "nothing is too fast");

    fs::write(&setup.rules, "allow * *\n").unwrap();
    RulesFile::new(&setup.rules).change(|rules| rules.set_limit(&Part::EVERYTHING, Some(limit))).unwrap();
    setup.switch(true).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err(), "the limit is reached");
    setup.switch(false).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    setup.switch(true).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err(), "it still is");
}

#[tokio::test]
async fn doorman_stays_off_after_a_restart_and_downloads_nothing() {
    let setup = Setup::new("block * *\n", Some(echo_server().await), &[]).await;
    setup.switch(false).await;
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    let setup = setup.restart().await;
    assert!(!*setup.firewall.switch().borrow() && setup.reaches("example.com").await);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let downloads = || setup.mac.log.lock().unwrap().iter().filter(|line| line.starts_with("asked https")).count();
    assert_eq!(downloads(), 0);
    assert!(!setup.update_blocklists().await[0].waits);
    assert_eq!(downloads(), 1, "unless someone asks for it");
}

/// Each address on the list has the speed for itself, and the list can change at any time.
#[tokio::test]
async fn streaming_sites_have_a_speed() {
    let setup = Setup::new("allow * *\nslow streaming to 0.1 Mbit/s\n", Some(echo_server().await), &[]).await;
    let page = |host: &str| [format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes(), vec![7; 50_000]].concat();
    let is_slow = async |host: &str| {
        let page = page(host);
        let exchange = exchange(setup.connect().await, &page);
        timeout(Duration::from_millis(500), exchange).await.is_err()
    };
    assert!(is_slow("rr1.googlevideo.com").await && !is_slow("www.youtube.com").await);
    let sites = StreamingSites::new(&setup.rules);
    let (name, host) = ("My TV".parse().unwrap(), "*.mytv.example".parse().unwrap());
    assert!(!is_slow("live.mytv.example").await);
    sites.add(&name, Some(&host)).unwrap();
    sites.remove(&"YouTube".parse().unwrap(), None).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(is_slow("live.mytv.example").await && !is_slow("rr1.googlevideo.com").await);
    let _ = fs::remove_file(setup.rules.with_extension("streaming-sites"));
}

const LIST: &str = "https://example.com/ads.txt";

#[tokio::test]
async fn blocks_the_hosts_on_a_list() {
    let setup = Setup::new("allow * *\nallow * good.ads.com\n", Some(echo_server().await), &[]).await;
    *setup.mac.blocklist.lock().unwrap() = Some(("ads.com\n".to_string(), 1));
    assert!(setup.reaches("x.ads.com").await);
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("x.ads.com").await && setup.reaches("good.ads.com").await);
    let status = setup.blocklists().await;
    assert_eq!((status[0].source.to_string().as_str(), status[0].entries), (LIST, 1));
    assert_eq!(status[0].updated, Some(on(LAST_OF_JANUARY)));

    let connection = |host: &str| format!("/usr/bin/curl\t{host}\t1.2.3.4:443").parse::<Connection>().unwrap();
    let (socket, connections) = (setup.socket.clone(), ["x.ads.com", "example.com"].map(connection));
    let listed = spawn_blocking(move || doorman::listed(socket, &connections)).await.unwrap().unwrap();
    assert_eq!(listed, [Some(Subject::Place), None]);

    ListsInUse::new(&setup.rules).remove(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(setup.reaches("x.ads.com").await && setup.blocklists().await.is_empty());
}

impl Setup {
    /// Uses this text as the imported list "Mine".
    async fn import(&self, list: &str) {
        let name: ListName = "Mine".parse().unwrap();
        OwnLists::new(&self.rules).save(&name, list.into()).unwrap();
        ListsInUse::new(&self.rules).add(&"Mine".parse().unwrap()).unwrap();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
    }
}

#[tokio::test]
async fn an_imported_list_applies_as_soon_as_it_changes() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.import("ads*.example.com\n").await;
    assert!(!setup.reaches("ads-7.example.com").await && setup.reaches("example.com").await);
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    setup.import("example.org\n127.0.0.*\n").await;
    assert!(open.read(&mut [0; 8]).await.is_err(), "the server's address is on the list now");
    assert!(!setup.reaches("example.com").await);
    setup.import("example.org\n").await;
    assert!(setup.reaches("ads-7.example.com").await && !setup.reaches("example.org").await);
    let lists: Vec<_> = setup.log(1).await.into_iter().map(|logged| logged.list).collect();
    assert_eq!(lists.iter().flatten().collect::<Vec<_>>(), ["Mine"; 4], "for each connection that it blocked");
    let status = &setup.blocklists().await[0];
    assert_eq!((status.source.to_string().as_str(), status.entries, &status.updated), ("Mine", 1, &None));
}

/// Since version 0.4, "Gambling" stands for Doorman's own list.
#[tokio::test]
async fn an_older_list_with_the_name_of_a_purpose_gets_another_one() {
    let old = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let folder = old.rules.with_extension("lists");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("gambling.txt"), "# name: gambling\ncasino.example\n").unwrap();
    fs::write(old.rules.with_extension("blocklists"), "gambling\n# other.example is fine\n").unwrap();
    let setup = old.restart().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("casino.example").await);
    let status = &setup.blocklists().await[0];
    assert_eq!((status.source.to_string().as_str(), status.entries), ("gambling (imported)", 1));
    let in_use = fs::read_to_string(old.rules.with_extension("blocklists")).unwrap();
    assert_eq!(in_use, "gambling (imported)\n# other.example is fine\n");
}

#[tokio::test]
async fn a_program_can_be_on_a_list() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.import("/usr/bin/cu* *\n").await;
    assert!(!setup.reaches("example.com").await);
    fs::write(&setup.rules, "allow * *\nallow /usr/bin/curl *\n").unwrap();
    assert!(setup.reaches("example.com").await, "a rule that names it comes first");
}

/// An app can ask for many web addresses on one connection.
#[tokio::test]
async fn a_list_can_block_single_web_addresses() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    setup.import("http://example.com/ads/*\nhttp://*/*?*utm_id=*\n").await;
    let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: example.com\r\n\r\n");

    let mut app = setup.connect().await;
    app.write_all(request("/ads/1.js").as_bytes()).await.unwrap();
    assert_eq!(app.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);

    let mut app = setup.connect().await;
    app.write_all(request("/news").as_bytes()).await.unwrap();
    let (mut stream, _) = server.accept().await.unwrap();
    let mut received = vec![0; 200];
    let length = stream.read(&mut received).await.unwrap();
    assert_eq!(received[..length], *request("/news").as_bytes());
    stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").await.unwrap();
    assert!(app.read(&mut received).await.unwrap() > 0);
    app.write_all(request("/page?a=1&utm_id=7").as_bytes()).await.unwrap();
    assert_eq!(app.read(&mut received).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    let rest = stream.read(&mut received).await;
    assert!(rest.is_err() || rest.is_ok_and(|length| length == 0), "the server hears nothing of it");

    let log = setup.log(1).await;
    let blocked: Vec<_> = log.iter().filter(|logged| logged.action == Action::Block).collect();
    let paths: Vec<_> = blocked.iter().map(|logged| logged.path.as_deref().unwrap()).collect();
    assert_eq!(paths, ["/ads/1.js", "/page"], "without what follows the question mark");
    assert!(blocked.iter().all(|logged| logged.list.as_deref() == Some("Mine")));
}

/// It only downloads a list again when the server has a new version.
#[tokio::test]
async fn updates_a_list_once_a_week() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let asked = |setup: &Setup| {
        let log = setup.mac.log.lock().unwrap();
        log.iter()
            .filter_map(|line| line.strip_prefix("asked https://example.com/ads.txt for "))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    *setup.mac.blocklist.lock().unwrap() = Some(("ads.com\n".to_string(), 1));
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(2_200)).await;
    assert_eq!(asked(&setup), ["None"]);

    let in_days = |days: u32| on(LAST_OF_JANUARY).in_minutes(days * 24 * 60);
    *setup.mac.now.lock().unwrap() = in_days(6);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(asked(&setup), ["None"], "large lists change every day, and each version costs data");
    *setup.mac.now.lock().unwrap() = in_days(7);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(asked(&setup), ["None", "Some(\"1\")"]);
    assert!(!setup.reaches("ads.com").await);

    *setup.mac.blocklist.lock().unwrap() = Some(("tracker.com\n".to_string(), 2));
    *setup.mac.now.lock().unwrap() = in_days(14);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(setup.reaches("ads.com").await && !setup.reaches("tracker.com").await);
}

impl Setup {
    /// As when someone clicks the button for it.
    async fn update_blocklists(&self) -> Vec<BlocklistStatus> {
        let socket = self.socket.clone();
        spawn_blocking(move || BlocklistStatus::update(socket)).await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        self.blocklists().await
    }
}

/// So that people see whether somebody still looks after it.
#[tokio::test]
async fn says_what_the_latest_version_of_a_list_has_changed() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let serve = |text: &str, version| *setup.mac.blocklist.lock().unwrap() = Some((text.to_string(), version));
    let day = |text: &str| Some(text.parse::<Day>().unwrap());
    serve("# Last modified: 30 Jan 2027 07:49 UTC\nads.com\nold.com  # since 2019\n", 1);
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let status = &setup.blocklists().await[0];
    assert_eq!((status.changed, status.difference), (day("2027-01-30"), None), "it is the first version");

    serve("# Last modified: 31 Jan 2027 07:49 UTC\nads.com\nnew.com\nmore.com\n", 2);
    let status = &setup.update_blocklists().await[0];
    let difference = Some(Difference { added: 2, removed: 1 });
    assert_eq!((status.entries, status.changed, status.difference), (3, day("2027-01-31"), difference));
    assert!(!setup.reaches("new.com").await && setup.reaches("old.com").await);

    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    serve("# Last modified: 1 Feb 2027 07:49 UTC\nmore.com\nnew.com\nads.com\n", 3);
    let status = &setup.update_blocklists().await[0];
    assert_eq!((status.changed, status.difference), (day("2027-01-31"), difference), "only its date is new");
    assert_eq!(status.updated, Some(on(LAST_OF_JANUARY.next())));
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(&setup.blocklists().await[0], status);

    // As Doorman 0.3 has left it
    let copy = fs::read_dir(setup.usage.join("blocklists")).unwrap().next().unwrap().unwrap().path();
    let text = fs::read_to_string(&copy).unwrap();
    let list = text.split_once('\n').unwrap().1;
    fs::write(&copy, format!("{} 3\n{list}", on(LAST_OF_JANUARY.next()))).unwrap();
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let status = &setup.blocklists().await[0];
    assert_eq!((status.entries, status.changed, status.difference), (3, day("2027-02-01"), None));

    *setup.mac.blocklist.lock().unwrap() = Some(("ads.com\n".to_string(), 4));
    let status = &setup.update_blocklists().await[0];
    let difference = Some(Difference { added: 0, removed: 2 });
    assert_eq!((status.changed, status.difference), (day("2027-02-01"), difference), "without a date, it is today");
}

/// Otherwise half a list could remain when the disk is full or the Mac loses power, and the server would call it the
/// latest version.
#[tokio::test]
async fn a_new_version_replaces_the_copy_in_one_step() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    *setup.mac.blocklist.lock().unwrap() = Some(("ads.com\n".to_string(), 1));
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let copies = || fs::read_dir(setup.usage.join("blocklists")).unwrap().map(|file| file.unwrap().path());
    let mut reader = fs::File::open(copies().next().unwrap()).unwrap();
    *setup.mac.blocklist.lock().unwrap() = Some(("tracker.com\n".to_string(), 2));
    setup.update_blocklists().await;
    let mut old = String::new();
    reader.read_to_string(&mut old).unwrap();
    assert!(old.ends_with("\nads.com\n"), "{old}");
    let files: Vec<_> = copies().map(|copy| fs::read_to_string(copy).unwrap()).collect();
    assert!(files.len() == 1 && files[0].ends_with("\ntracker.com\n"), "{files:?}");
}

/// One list for each purpose, from the addresses that someone has chosen.
#[tokio::test]
async fn a_purpose_has_one_list_without_duplicates() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let [domains, hosts, ..] = Purpose::Gambling.lists() else { panic!("it has several") };
    setup.mac.blocklists.lock().unwrap().extend([
        (domains.address.to_string(), ("bets.example\ncasino.example\n".to_string(), 1)),
        (hosts.address.to_string(), ("0.0.0.0 www.bets.example\n0.0.0.0 slots.example\n".to_string(), 1)),
    ]);
    let (lists, gambling) = (ListsInUse::new(&setup.rules), ListSource::Purpose(Purpose::Gambling));
    lists.add(&gambling).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let entries = |status: Vec<BlocklistStatus>| -> BTreeMap<String, usize> {
        status.into_iter().map(|list| (list.source.to_string(), list.entries)).collect()
    };
    let expected = [("Gambling", 3), (domains.address, 2), (hosts.address, 2)];
    assert_eq!(entries(setup.blocklists().await), expected.map(|(list, count)| (list.to_string(), count)).into());
    assert!(!setup.reaches("x.casino.example").await && !setup.reaches("slots.example").await);
    assert!(setup.reaches("x.slots.example").await, "a hosts file names single hosts");
    let logged: Vec<_> = setup.log(1).await.into_iter().filter_map(|logged| logged.list).collect();
    assert_eq!(logged, [domains.address, hosts.address], "the log says which one to switch off");

    lists.remove(&hosts.address.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(setup.reaches("slots.example").await && !setup.reaches("www.bets.example").await);
    assert_eq!(entries(setup.blocklists().await)["Gambling"], 2);
}

#[tokio::test]
async fn a_list_stays_in_force_without_its_server() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    ListsInUse::new(&setup.rules).add(&LIST.parse().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let status = &setup.blocklists().await[0];
    assert_eq!((status.entries, status.updated, status.problem.as_deref()), (0, None, Some("offline")));
    assert_eq!(setup.mac.problems.lock().unwrap()[0], "can't update a blocklist: offline", "the list is a detail");

    *setup.mac.blocklist.lock().unwrap() = Some(("ads.com\n".to_string(), 1));
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    *setup.mac.blocklist.lock().unwrap() = None;
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY).in_minutes(7 * 24 * 60);
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("ads.com").await);
    let status = &setup.blocklists().await[0];
    assert_eq!((status.entries, status.updated), (1, Some(on(LAST_OF_JANUARY))));
}

/// Someone who hasn't decided about an app may wonder why it doesn't work.
#[tokio::test]
async fn tells_once_a_day_about_an_app_without_a_rule() {
    let setup = Setup::new("block * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    for _ in 0..3 {
        assert!(!setup.reaches("example.com").await);
    }
    let curl = News::Blocked(BlockedApps(vec!["/usr/bin/curl".parse().unwrap()]));
    assert_eq!(news.recv().await.unwrap(), curl);
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    assert!(!setup.reaches("example.com").await);
    assert_eq!(news.recv().await.unwrap(), curl);
    assert!(news.try_recv().is_err());
}

/// Once a day for each app and host. Whether someone sees it is up to their settings.
#[tokio::test]
async fn warns_at_once_only_about_what_is_almost_certain() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    for host in ["www.paypal.com", "www.paypa1.com", "www.paypa1.com", "example.com"] {
        assert!(setup.reaches(host).await);
    }
    assert_eq!(next_warning(&mut news).await, (WarningKind::Imitation, "curl → www.paypa1.com".to_string()));
    assert!(news.try_recv().is_err(), "nothing else");
}

/// Also if the connection was open already when the list came.
#[tokio::test]
async fn warns_about_an_app_that_wants_to_reach_criminals() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    let mut open = setup.connect().await;
    open.write_all(b"GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n").await.unwrap();
    let list = Purpose::Scams.lists()[0].address;
    setup.mac.blocklists.lock().unwrap().insert(list.to_string(), ("evil.example\n".to_string(), 1));
    ListsInUse::new(&setup.rules).add(&list.parse().unwrap()).unwrap();
    assert_eq!(next_warning(&mut news).await, (WarningKind::Scam, "curl → evil.example".to_string()));
    assert!(!setup.reaches("evil.example").await && news.try_recv().is_err(), "once a day is enough");
}

async fn next_warning(news: &mut mpsc::UnboundedReceiver<News>) -> (WarningKind, String) {
    let next = timeout(Duration::from_secs(20), news.recv()).await.expect("there is no warning").unwrap();
    let News::Warning(warning) = next else { panic!("{next:?} is no warning") };
    (warning.kind, warning.title())
}

#[tokio::test]
async fn tells_nothing_about_what_someone_has_decided() {
    let mut all_news = Vec::new();
    for rules in [
        "block * *\nblock /usr/bin/curl *\n",
        "allow * *\nblock * example.com\n",
        "block * *\nallow /usr/bin/curl *\nlimit 0.001 KB a day\n",
        "allow * *\n",
    ] {
        let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
        let news = setup.news().await;
        setup.reaches("example.com").await;
        all_news.push((setup, news, rules));
    }
    tokio::time::sleep(Duration::from_millis(1_200)).await; // the limit is reached now
    for (setup, ..) in &all_news {
        setup.reaches("example.com").await;
    }
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    for (_, news, rules) in &mut all_news {
        assert!(news.try_recv().is_err(), "{rules}");
    }
}

#[tokio::test]
async fn says_which_network_this_mac_is_on() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let read = || {
        let socket = setup.socket.clone();
        async { spawn_blocking(|| Router::read(socket)).await.unwrap().unwrap() }
    };
    assert_eq!(read().await, []);
    let router = "a4:91:b1:00:11:22".parse().unwrap();
    *setup.mac.routers.lock().unwrap() = vec![router];
    assert_eq!(read().await, [router]);
}

/// Someone who has scheduled it hears of it, because apps may not connect any more.
#[tokio::test]
async fn uses_a_profile_at_its_times_and_says_so() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.change("add-profile Work allow-list").await.unwrap();
    let mut news = setup.news().await;
    setup.change("schedule Work 2027-01-31 11:00-13:00").await.unwrap();
    assert_eq!(news.recv().await.unwrap().to_string(), "scheduled until 2027-01-31 13:00:00 Work");
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    *setup.mac.now.lock().unwrap() = "2027-01-31 13:00:00".parse().unwrap();
    assert_eq!(news.recv().await.unwrap().to_string(), "scheduled again Default");
    exchange(setup.connect().await, b"hello").await.unwrap();
    assert_eq!(setup.change("schedule Work never").await, Ok(String::new()));

    assert_eq!(news.recv().await.unwrap().to_string(), "/usr/bin/curl", "that couldn't connect in between");
    setup.change("block *").await.unwrap();
    setup.change("schedule off 2027-01-31 13:00-14:00").await.unwrap();
    assert_eq!(news.recv().await.unwrap().to_string(), "off");
    assert_eq!(news.recv().await.unwrap().to_string(), "scheduled until 2027-01-31 14:00:00 Off");
    exchange(setup.connect().await, b"hello").await.unwrap();
    *setup.mac.now.lock().unwrap() = "2027-01-31 14:00:00".parse().unwrap();
    assert_eq!(news.recv().await.unwrap().to_string(), "on");
    assert_eq!(news.recv().await.unwrap().to_string(), "scheduled again Default");
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
}

#[tokio::test]
async fn uses_the_profile_of_a_network() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let (profiles, travel) = (Profiles::new(&setup.rules), "Travel".parse().unwrap());
    let network: Network = "a4:91:b1:00:11:22 Hotel".parse().unwrap();
    profiles.add(&travel, Kind::AllowList).unwrap();
    profiles.add_network(&travel, network.clone()).unwrap();
    *setup.mac.routers.lock().unwrap() = vec![network.router];
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert!(setup.mac.log.lock().unwrap().contains(&"uses the profile Travel from now on".to_string()));
}

/// A network belongs to one profile. Someone could wonder later why the other one isn't used there any more.
#[tokio::test]
async fn says_from_which_profile_a_network_moves() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let profiles = Profiles::new(&setup.rules);
    for name in ["One", "Two"] {
        profiles.add(&name.parse().unwrap(), Kind::AllowList).unwrap();
    }
    let question = |rest: &str| format!("use the profile {rest}\n\nAsked by claude, Terminal");
    assert_eq!(setup.change("add-network One Home").await.unwrap_err(), format!("this {PC} isn't on a network"));
    assert!(setup.questions().is_empty(), "so nobody has to say yes to nothing");
    *setup.mac.routers.lock().unwrap() = vec!["a4:91:b1:00:11:22".parse().unwrap()];
    for (command, asked, answer) in [
        ("add-network One Home", "“One” by itself on this network, “Home”", ""),
        ("add-network One Office", "“One” by itself on this network, “Office”", ""), // only its name is new
        (
            "add-network Two Home",
            "“Two” by itself on this network, “Home”, and no longer the profile “One”",
            "This network has moved from the profile One to Two.\n",
        ),
        (
            "add-network One Home a4:91:b1:00:11:22",
            "“One” by itself on the network “Home” with the router a4:91:b1:00:11:22, and no longer the profile “Two”",
            "This network has moved from the profile Two to One.\n",
        ),
        (
            "add-network Two Hotel 00:11:22:33:44:55",
            "“Two” by itself on the network “Hotel” with the router 00:11:22:33:44:55",
            "",
        ),
    ] {
        assert_eq!(setup.change(command).await, Ok(answer.to_string()), "{command}");
        assert_eq!(setup.questions(), [question(asked)], "{command}");
    }
    let networks = |name: &str| {
        let profile = profiles.list().unwrap().into_iter().find(|profile| profile.name.to_string() == name).unwrap();
        profile.networks.into_iter().map(|network| network.name).collect::<Vec<_>>()
    };
    assert_eq!((networks("One"), networks("Two")), (vec!["Home".to_string()], vec!["Hotel".to_string()]));
}

#[tokio::test]
async fn counts_what_an_app_sends_and_receives() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, &[7; 100_000]).await.unwrap();
    setup.wait_for_usage(200_000, 200_000).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    setup.wait_for_usage(200_010, 200_010).await;
    let DataUse { app, .. } = setup.activity().await.data.remove(0);
    assert_eq!(app.to_string(), "/usr/bin/curl");
}

/// A download that takes an hour has to show up while it runs.
#[tokio::test]
async fn counts_while_a_connection_is_open() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n").await.unwrap(); // 37 bytes
    let (mut stream, _) = server.accept().await.unwrap();
    stream.write_all(&[7; 1_000]).await.unwrap();
    app.read_exact(&mut [0; 1_000]).await.unwrap();
    setup.wait_for_usage(1_037, 1_037).await;
}

/// Such as from connecting a dongle until disconnecting it.
#[tokio::test]
async fn a_session_lasts_as_long_as_the_network() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let connect_to = |way_out| *setup.mac.way_out.lock().unwrap() = way_out;
    let at = |hour| Moment { hour, ..on(LAST_OF_JANUARY) };
    let set_time = |moment| *setup.mac.now.lock().unwrap() = moment;
    let dongle = WayOut { interface: 5, router: [192, 168, 8, 1].into() };
    assert_eq!(setup.activity().await.session, None, "there was no network yet");

    connect_to(Some(dongle));
    let mut app = setup.connect().await; // stays open all the time
    app.write_all(&[7; 1_000]).await.unwrap();
    setup.wait_for_session(Some(at(12)), [1_000, 1_000, 1_000]).await;
    set_time(at(13));
    connect_to(None);
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    setup.wait_for_session(Some(at(12)), [1_000, 1_000, 1_000]).await; // stays until the next one
    connect_to(Some(dongle));
    setup.wait_for_session(Some(at(13)), [0, 1_000, 1_000]).await;

    set_time(at(14));
    app.write_all(&[7; 500]).await.unwrap();
    setup.wait_for_session(Some(at(13)), [500, 1_500, 1_500]).await;
    let wifi_with_the_same_address = WayOut { interface: 4, ..dongle };
    connect_to(Some(wifi_with_the_same_address));
    setup.wait_for_session(Some(at(14)), [0, 1_500, 1_500]).await;

    app.write_all(&[7; 200]).await.unwrap();
    setup.wait_for_session(Some(at(14)), [200, 1_700, 1_700]).await;
    set_time(at(15));
    let socket = setup.socket.clone();
    spawn_blocking(move || Activity::begin_session(socket)).await.unwrap().unwrap();
    setup.wait_for_session(Some(at(15)), [0, 1_700, 1_700]).await; // someone wants to count from now on
}

/// The firewall has a part of it only in its memory.
#[tokio::test]
async fn forgets_what_apps_have_done() {
    let setup = Setup::new("allow * *\nlimit 1 KB a day\n", Some(echo_server().await), &[]).await;
    *setup.mac.way_out.lock().unwrap() = Some(WayOut { interface: 5, router: [192, 168, 8, 1].into() });
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    exchange(setup.connect().await, b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n").await.unwrap();
    setup.wait_for_usage(79, 79).await;
    assert!(!setup.icon("example.com").await.is_empty() || setup.usage.join("icons").exists());

    setup.change("reset history").await.unwrap();
    assert_eq!(setup.questions().len(), 1);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let Activity { data, recent, limits, places, .. } = setup.activity().await;
    assert_eq!(
        (data.len(), recent.len(), places.len(), limits[0].used),
        (0, 0, 0, 0),
        "{data:?} {recent:?} {places:?}"
    );
    let log = setup.log(30).await;
    assert_eq!(log.iter().map(|line| (line.is_open, line.sent)).collect::<Vec<_>>(), [(true, 0)], "what is still open");
    let icons = fs::read_dir(setup.usage.join("icons")).map_or(0, Iterator::count);
    assert_eq!(icons, 0, "they say which sites someone has visited");

    open.write_all(b"again").await.unwrap();
    setup.wait_for_usage(5, 5).await;
    setup.firewall.save();
    let setup = setup.restart().await;
    setup.wait_for_usage(5, 5).await;
    assert_eq!(setup.log(30).await.iter().map(|line| line.sent).sum::<u64>(), 5);
}

/// macOS can take the network away for a moment, such as when it sets it up again.
#[tokio::test]
async fn a_session_goes_on_after_a_moment_without_a_network() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let wifi = Some(WayOut { interface: 4, router: [192, 168, 1, 1].into() });
    let set_way_out = |way_out| *setup.mac.way_out.lock().unwrap() = way_out;
    set_way_out(wifi);
    let mut app = setup.connect().await; // stays open all the time
    app.write_all(&[7; 1_000]).await.unwrap();
    let start = on(LAST_OF_JANUARY);
    setup.wait_for_session(Some(start), [1_000, 1_000, 1_000]).await;
    *setup.mac.now.lock().unwrap() = on(Day { year: 2027, month: 2, day: 1 });
    set_way_out(None);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    set_way_out(wifi);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_session(Some(start), [1_000, 0, 0]).await; // into the next month, too
}

#[tokio::test]
async fn a_blocked_app_uses_no_data() {
    let setup = Setup::new("block * *\n", Some(echo_server().await), &[]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(setup.activity().await.data, []);
}

/// So that people see which site is behind an app's data.
#[tokio::test]
async fn the_data_of_an_app_is_known_for_each_host() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let send = async |host: &str, bytes: usize| {
        let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let request = request.clone() + &"7".repeat(bytes - request.len());
        exchange(setup.connect().await, request.as_bytes()).await.unwrap();
    };
    send("video.example", 5_000).await;
    send("video.example", 5_000).await;
    send("www.example.com", 500).await;
    exchange(setup.connect().await, &[7; 100]).await.unwrap();
    setup.wait_for_usage(21_200, 21_200).await;
    let activity = setup.activity().await;
    let host = |place: &PlaceUse| place.host.as_ref().unwrap().to_string();
    let today: BTreeMap<String, u64> = activity.places.iter().map(|place| (host(place), place.data.today)).collect();
    let address = setup.mac.server.unwrap().ip().to_string();
    let expected = [("video.example", 20_000), ("www.example.com", 1_000), (address.as_str(), 200)];
    assert_eq!(today, expected.map(|(host, bytes)| (host.to_string(), bytes)).into());
    let video = &activity.places.iter().find(|place| host(place) == "video.example").unwrap().data;
    assert_eq!((video.app.as_str(), video.speed), ("/usr/bin/curl", 20_000 / 10), "on average over ten seconds");
    assert_eq!(activity.data[0].speed, activity.places.iter().map(|place| place.data.speed).sum::<u64>());

    let folder = setup.usage.join("places");
    setup.firewall.save();
    fs::write(folder.join("2027-01-20"), "7 old.example /usr/bin/curl\n").unwrap();
    let setup = setup.restart().await;
    let hosts = async |setup: &Setup| setup.activity().await.places.iter().map(host).collect::<Vec<_>>().join(" ");
    assert!(hosts(&setup).await.contains("video.example") && hosts(&setup).await.contains("old.example"));
    LogLimit::change(&setup.rules, KeepLog::days(7)).unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!folder.join("2027-01-20").exists(), "it stays only as long as the log");
}

/// They use UDP, which doesn't pass through Doorman.
#[tokio::test]
async fn calls_and_games_count_too() {
    let setup = Setup::new("allow * *\nlimit 1 KB a day\nlimit example.com 1 KB a day\n", None, &[]).await;
    setup.mac.sockets.lock().unwrap().insert(CALL.local.port(), "/usr/bin/curl");
    let flow = |id, bytes| call(id, CALL.local.port(), bytes);
    let of_nobody = call(2, 50_001, 5_000);
    tokio::time::sleep(Duration::from_millis(100)).await; // what is there at the first look isn't new
    setup.set_flows(&[flow(1, 300), of_nobody]);
    setup.wait_for_usage(300, 300).await;
    assert_eq!(setup.activity().await.data.len(), 1, "nobody knows whose the other one is");
    setup.set_flows(&[flow(1, 500), flow(3, 50)]);
    setup.wait_for_usage(550, 550).await;
    setup.set_flows(&[]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let Activity { places, limits, .. } = setup.activity().await;
    assert_eq!(places.iter().map(|place| (&place.host, place.data.today)).collect::<Vec<_>>(), [(&None, 550)]);
    let limits: Vec<(String, u64)> = limits.iter().map(|usage| (usage.part.to_string(), usage.used)).collect();
    assert_eq!(limits, [("*".to_string(), 550), ("site:example.com".to_string(), 0)]);

    // As when a VPN carries it for a while.
    setup.set_flows(&[Flow { counts: false, ..flow(4, 9_000) }]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.set_flows(&[flow(4, 9_100)]);
    setup.wait_for_usage(650, 650).await;
    *setup.mac.flows.lock().unwrap() = None;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.set_flows(&[flow(4, 9_150)]);
    setup.wait_for_usage(700, 700).await;
    let log = setup.mac.log.lock().unwrap().join("\n");
    assert_eq!(log.matches("can't count calls and games: no such device").count(), 1, "{log}");

    setup.firewall.save();
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.set_flows(&[flow(4, 9_350)]);
    setup.wait_for_usage(900, 900).await; // what it had used before the restart isn't new
}

/// pf blocks the ports that they use.
#[tokio::test]
async fn calls_and_games_of_a_blocked_app_stop() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let look_up = Flow { remote: "198.51.100.1:53".parse().unwrap(), ..call(3, 50_002, 60) };
    *setup.mac.sockets.lock().unwrap() =
        [(50_000, "/usr/bin/curl"), (50_001, "/opt/game"), (50_002, "/usr/bin/curl"), (50_003, "/usr/bin/curl")].into();
    tokio::time::sleep(Duration::from_millis(100)).await;
    setup.set_flows(&[call(1, 50_000, 300), call(2, 50_001, 300), look_up]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[]).await;

    setup.change("block /usr/bin/curl").await.unwrap();
    setup.wait_for_stopped(&[50_000]).await; // every app needs the look-ups, and one part of macOS makes most of them
    assert_eq!(setup.recent().await, ["block /usr/bin/curl calls"], "the menu shows what happens");
    setup.set_flows(&[call(2, 50_001, 600)]); // pf forgets a flow that it blocks
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[50_000]).await; // but the app can go on trying
    setup.set_flows(&[call(2, 50_001, 600), call(4, 50_003, 100)]);
    setup.wait_for_stopped(&[50_000, 50_003]).await;
    setup.mac.sockets.lock().unwrap().remove(&50_000);
    setup.wait_for_stopped(&[50_003]).await; // another app can get that port now
    setup.change("allow /usr/bin/curl").await.unwrap();
    setup.wait_for_stopped(&[]).await;

    setup.change("limit Default /opt/game 1 KB a day").await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.set_flows(&[call(2, 50_001, 2_600)]);
    setup.wait_for_stopped(&[50_001]).await;
    setup.change("limit Default /opt/game none").await.unwrap();
    setup.wait_for_stopped(&[]).await;
    setup.change("block * 203.0.113.0/24").await.unwrap();
    setup.wait_for_stopped(&[50_001]).await;
    setup.change("off").await.unwrap();
    setup.wait_for_stopped(&[]).await; // Doorman is off
}

/// Such as one that WhatsApp has opened during an update of Doorman. It can last for hours.
#[tokio::test]
async fn a_connection_from_before_its_start_ends_with_its_app() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let set = |connections: &[OlderConnection]| {
        *setup.mac.older_connections.lock().unwrap() = Some(connections.to_vec());
    };
    let messages = older("/Applications/Chat.app/Contents/MacOS/Chat", 50_000, "203.0.113.9:443");
    let download = older("/usr/bin/curl", 50_001, "203.0.113.9:443");
    let printer = older("/usr/bin/curl", 50_002, "192.168.1.9:631");
    set(&[messages.clone(), download.clone(), printer.clone()]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[]).await; // they go on

    setup.change("block /Applications/Chat.app").await.unwrap();
    setup.wait_for_stopped(&[50_000]).await;
    let line = &setup.log(1).await[0];
    assert_eq!((line.program.as_str(), line.action), (messages.app.as_str(), Action::Block));
    assert_eq!((line.address, line.is_call), (messages.remote, false));
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(setup.log(1).await.len(), 1, "it is there once");
    *setup.mac.older_connections.lock().unwrap() = None;
    tokio::time::sleep(Duration::from_millis(600)).await;
    setup.wait_for_stopped(&[50_000]).await; // it may still be there
    set(&[download.clone(), printer.clone()]);
    setup.wait_for_stopped(&[]).await; // the app has heard it

    setup.change("allow /Applications/Chat.app").await.unwrap();
    setup.change("limit Default /usr/bin/curl 1 KB a day").await.unwrap();
    setup.wait_for_stopped(&[]).await;
    setup.change("block /usr/bin/curl 203.0.113.9").await.unwrap();
    setup.wait_for_stopped(&[50_001]).await;
    setup.change("off").await.unwrap();
    setup.wait_for_stopped(&[]).await;
}

/// The servers of a call answer over TCP too.
#[tokio::test]
async fn an_older_connection_can_serve_a_call() {
    let setup = Setup::new("allow * *\nblock /usr/bin/curl calls\n", None, &[]).await;
    let messages = older("/usr/bin/curl", 50_000, "203.0.113.9:443");
    let call = older("/usr/bin/curl", 50_001, "203.0.113.9:3478");
    *setup.mac.older_connections.lock().unwrap() = Some(vec![messages, call]);
    setup.wait_for_stopped(&[50_001]).await;
}

/// A phone in the same network gets a call straight from the Mac. That costs no data, and neither does one past a VPN, or
/// over Wi-Fi while a dongle leads to the internet.
#[tokio::test]
async fn a_blocked_app_cant_call_in_any_network() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    *setup.mac.sockets.lock().unwrap() =
        [(50_000, "/usr/bin/curl"), (50_001, "/usr/bin/curl"), (50_002, "/opt/game"), (50_003, "/opt/game")].into();
    let phone = |id, port| Flow { remote: "192.168.1.9:37145".parse().unwrap(), counts: false, ..call(id, port, 300) };
    let elsewhere = Flow { interface: "en1".into(), counts: false, ..call(2, 50_001, 300) };
    setup.set_flows(&[phone(1, 50_000), elsewhere, phone(3, 50_002)]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[]).await;
    setup.change("block /usr/bin/curl").await.unwrap();
    setup.wait_for_stopped(&[50_000, 50_001]).await;

    // A limit is only for what costs data.
    setup.change("limit Default /opt/game 1 KB a day").await.unwrap();
    setup.set_flows(&[phone(3, 50_002), call(4, 50_003, 2_600)]);
    setup.wait_for_stopped(&[50_000, 50_001, 50_003]).await;
}

/// A part of macOS gets the Mac its address there. And apps find printers and other devices.
#[tokio::test]
async fn an_allow_list_leaves_the_own_network_working() {
    let setup = Setup::new("block * *\n", None, &[]).await;
    let to = |id, port, remote: &str| Flow { remote: remote.parse().unwrap(), counts: false, ..call(id, port, 300) };
    let music = "/Applications/Music.app/Contents/MacOS/Music";
    *setup.mac.sockets.lock().unwrap() = [
        (68, "/usr/libexec/configd"),
        (5353, music), // it shares this port with the part of macOS that finds devices
        (50_000, music),
        (50_001, music),
        (50_002, "/usr/libexec/timed"),
        (50_003, "/usr/libexec/avconferenced"),
    ]
    .into();
    setup.set_flows(&[
        to(1, 68, "192.168.1.1:67"),
        to(2, 5353, "224.0.0.251:5353"),
        to(3, 5353, "192.168.1.9:5353"),
        to(4, 50_000, "239.255.255.250:1900"),
        to(5, 50_001, "192.168.1.9:37145"),
        to(6, 50_002, "203.0.113.7:123"),
        to(7, 50_003, "192.168.1.9:16393"),
    ]);
    setup.wait_for_stopped(&[50_001, 50_002]).await;
    // It makes the calls of FaceTime.
    setup.change("block /usr/libexec/avconferenced").await.unwrap();
    setup.wait_for_stopped(&[50_001, 50_002, 50_003]).await;
}

/// Otherwise an app could get past its rule with the port that finds devices.
#[tokio::test]
async fn only_a_search_in_the_own_network_can_use_the_port_for_it() {
    let setup = Setup::new("block /usr/bin/curl *\n", None, &[]).await;
    setup.mac.sockets.lock().unwrap().insert(5353, "/usr/bin/curl");
    setup.set_flows(&[call(1, 5353, 300)]);
    setup.wait_for_stopped(&[5353]).await;
}

#[tokio::test]
async fn the_log_has_the_calls_that_had_to_stop() {
    let setup = Setup::new("block /usr/bin/curl *\n", None, &[]).await;
    setup.mac.sockets.lock().unwrap().insert(50_000, "/usr/bin/curl");
    setup.set_flows(&[call(1, 50_000, 300)]);
    setup.wait_for_stopped(&[50_000]).await;
    let lines: Vec<String> = setup.log(1).await.iter().map(|line| line.to_string().replace('\t', " ")).collect();
    assert_eq!(lines, ["2027-01-31 12:00:00 0 block /usr/bin/curl - - 203.0.113.7:3478 - 0 0 - - call - 0"]);
}

/// As with WhatsApp: its calls use UDP, and where that fails, TCP to the same servers. Its messages go to others.
#[tokio::test]
async fn only_the_calls_of_an_app_stop() {
    let server = parrot().await;
    let setup = Setup::new("allow * *\nblock /usr/bin/curl calls\n", Some(server), &[]).await;
    *setup.mac.sockets.lock().unwrap() =
        [(50_000, "/usr/bin/curl"), (50_001, "/opt/game"), (50_002, "/usr/bin/curl")].into();
    setup.set_flows(&[call(1, 50_000, 300), call(2, 50_001, 300)]);
    setup.wait_for_stopped(&[50_000]).await;
    assert_eq!(setup.recent().await, ["block /usr/bin/curl calls"]);
    let mut messages = setup.connect().await;
    let mut answer = [0; 5];
    messages.write_all(b"hello").await.unwrap();
    messages.read_exact(&mut answer).await.unwrap();

    setup.set_flows(&[Flow { remote: SocketAddr::new(server.ip(), 3478), ..call(3, 50_002, 300) }]);
    setup.wait_for_stopped(&[50_000, 50_002]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err(), "the call tries it over TCP");
    messages.write_all(b"again").await.unwrap();
    messages.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"again", "what was there before the call isn't a part of it");
    *setup.mac.app.lock().unwrap() = "/opt/game";
    exchange(setup.connect().await, b"hello").await.unwrap();

    *setup.mac.app.lock().unwrap() = "/usr/bin/curl";
    setup.change("remove /usr/bin/curl calls").await.unwrap();
    setup.wait_for_stopped(&[]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    let calls = setup.log(1).await.iter().map(|logged| (logged.address, logged.is_call)).collect::<BTreeSet<_>>();
    assert!(calls.contains(&(server, true)) && calls.contains(&(server, false)), "{calls:?}");
}

/// Such as one that goes over TCP because the network lets nothing else through. The way to find it out is the same for
/// all apps that use STUN.
#[tokio::test]
async fn a_call_over_tcp_stops_too() {
    const STUN: [u8; 20] = *b"\0\x03\0\0\x21\x12\xa4\x42twelve bytes";
    let setup = Setup::new("allow * *\n", Some(parrot().await), &[]).await;
    let framed = [&[0, 20], &STUN[..]].concat(); // behind its length, as in RFC 4571
    let mut open = Vec::new();
    for (begin, is_call) in [(&STUN[..], true), (&framed, true), (b"\0\x03\0\0twelve bytes", false), (b"hi", false)] {
        let mut connection = setup.connect().await;
        connection.write_all(begin).await.unwrap();
        connection.read_exact(&mut vec![0; begin.len()]).await.unwrap();
        open.push((connection, is_call));
    }
    setup.change("block /usr/bin/curl calls").await.unwrap();
    for (mut connection, is_call) in open {
        let answer = async {
            connection.write_all(b"hello").await?;
            connection.read_exact(&mut [0; 5]).await
        };
        assert_eq!(answer.await.is_err(), is_call);
    }
    assert!(
        exchange(setup.connect().await, &STUN).await.is_err() && exchange(setup.connect().await, b"hi").await.is_ok()
    );
    let (late_call, late) = tokio::join!(setup.exchange_late(&STUN), setup.exchange_late(b"hi"));
    assert!(late_call.is_err() && late.is_ok());

    // Nobody answers there, but Doorman decides before that.
    let relay =
        Setup::new("allow * *\nblock /usr/bin/curl calls\n", Some("127.0.0.1:3478".parse().unwrap()), &[]).await;
    assert!(exchange(relay.connect().await, b"hello").await.is_err());
    assert_eq!(relay.log(1).await[0].action, Action::Block);
}

/// A program that talks to very many others would fill the memory.
#[tokio::test]
async fn it_remembers_the_latest_servers_of_calls() {
    let server = echo_server().await;
    let setup = Setup::new("allow * *\nblock /opt/game calls\n", Some(server), &[]).await;
    setup.mac.sockets.lock().unwrap().insert(50_000, "/opt/game");
    *setup.mac.app.lock().unwrap() = "/opt/game";
    let to = |id: u64, ip: IpAddr| Flow { remote: SocketAddr::new(ip, 3478), ..call(id, 50_000, 300) };
    setup.set_flows(&[to(1, server.ip())]);
    setup.wait_for_stopped(&[50_000]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    let others = |id: u64| to(id, Ipv4Addr::from_bits(0xcb00_7100 + id as u32).into());
    setup.set_flows(&(2..200).map(others).collect::<Vec<_>>());
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
}

/// An app can call one server after the other from the same port.
#[tokio::test]
async fn a_port_stays_closed_while_the_app_has_it() {
    let setup = Setup::new("block /usr/bin/curl *\n", None, &[]).await;
    setup.mac.sockets.lock().unwrap().insert(50_000, "/usr/bin/curl");
    setup.set_flows(&[call(1, 50_000, 300)]);
    setup.wait_for_stopped(&[50_000]).await;
    setup.mac.other_ends.lock().unwrap().insert(50_000, "203.0.113.8:3478".parse().unwrap());
    setup.set_flows(&[]);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[50_000]).await;
    setup.mac.sockets.lock().unwrap().insert(50_000, "/opt/game");
    setup.wait_for_stopped(&[]).await;
}

/// An app that can't call tries again from other ports. Each of them works until Doorman has seen it.
#[tokio::test]
async fn looks_more_often_while_a_blocked_app_tries_to_call() {
    let setup = Setup::new("block /usr/bin/curl *\n", None, &[]).await;
    setup.mac.sockets.lock().unwrap().insert(50_000, "/usr/bin/curl");
    let looks = async || {
        let before = setup.mac.looks.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        setup.mac.looks.load(Ordering::Relaxed) - before
    };
    assert!(looks().await <= 2);
    setup.set_flows(&[call(1, 50_000, 300)]);
    setup.wait_for_stopped(&[50_000]).await;
    assert!(looks().await >= 4);
}

/// A SOCKS5 proxy that connects to nowhere: it notes what it was asked for, and sends everything back.
async fn socks_proxy() -> (u16, Arc<Mutex<Vec<String>>>) {
    socks(TcpListener::bind("127.0.0.1:0").await.unwrap())
}

fn socks(listener: TcpListener) -> (u16, Arc<Mutex<Vec<String>>>) {
    let (port, asked) = (listener.local_addr().unwrap().port(), Arc::<Mutex<Vec<String>>>::default());
    let notes = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let notes = notes.clone();
            tokio::spawn(async move {
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                stream.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 4];
                stream.read_exact(&mut request).await.unwrap();
                let length = if request[3] == 3 { stream.read_u8().await.unwrap() } else { 4 };
                let mut host = vec![0; length.into()];
                stream.read_exact(&mut host).await.unwrap();
                stream.read_u16().await.unwrap();
                let host = if request[3] == 3 { String::from_utf8(host).unwrap() } else { format!("{host:?}") };
                notes.lock().unwrap().push(host.clone());
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
                if host == "captive.apple.com" {
                    // First, because closing a connection with something unread can take the answer back.
                    assert!(stream.read(&mut [0; 1_000]).await.unwrap() > 0);
                    return stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n<TITLE>Success</TITLE>").await.unwrap();
                }
                let (mut from, mut to) = stream.split();
                let _ = tokio::io::copy(&mut from, &mut to).await;
                let _ = to.shutdown().await;
            });
        }
    });
    (port, asked)
}

#[tokio::test]
async fn chosen_connections_go_through_a_proxy() {
    let (port, asked) = socks_proxy().await;
    let asked = || asked.lock().unwrap().drain(..).collect::<Vec<_>>();
    let direct = echo_server().await;
    let setup = Setup::new("allow * *\n", Some(direct), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    assert_eq!(exchange(setup.connect().await, &page("a.example")).await.unwrap(), page("a.example"));
    assert_eq!(asked(), [""; 0], "nobody has chosen it yet");

    setup.change("proxy use work /usr/bin/curl").await.unwrap();
    setup.change("proxy use none /usr/bin/curl example.com country:DE").await.unwrap();
    assert_eq!(exchange(setup.connect().await, &page("a.example")).await.unwrap(), page("a.example"));
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
    assert_eq!(asked(), ["a.example", "[127, 0, 0, 1]"], "without a name, it is the address");
    assert_eq!(exchange(setup.connect().await, &page("www.example.com")).await.unwrap(), page("www.example.com"));
    *setup.mac.app.lock().unwrap() = "/usr/bin/nc";
    exchange(setup.connect().await, &page("a.example")).await.unwrap();
    assert_eq!(asked(), [""; 0], "an exception, and another app");
    *setup.mac.app.lock().unwrap() = "/usr/bin/curl";
    *setup.mac.country.lock().unwrap() = Some("DE".parse().unwrap());
    exchange(setup.connect().await, &page("a.example")).await.unwrap();
    assert_eq!(asked(), [""; 0], "a server in Germany");
    *setup.mac.country.lock().unwrap() = None;

    let log: Vec<Option<String>> =
        setup.log(1).await.iter().map(|line| line.proxy.as_ref().map(ProxyName::to_string)).collect();
    let work = Some("work".to_string());
    assert_eq!(log, [None, work.clone(), work, None, None, None]);
    assert_eq!(setup.proxies().await, format!("work  socks5://127.0.0.1:{port}\n"));
}

/// The connection alone would tell the site where someone is.
#[tokio::test]
async fn a_late_name_never_leads_around_a_proxy() {
    let (port, asked) = socks_proxy().await;
    let asked = || asked.lock().unwrap().drain(..).collect::<Vec<_>>();
    // Nothing answers there. So the app only gets through if Doorman waits for the name.
    let setup = Setup::new("allow * *\n", Some("127.0.0.1:443".parse().unwrap()), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work * secret.com").await.unwrap();
    assert_eq!(setup.exchange_late(&page("secret.com")).await.unwrap(), page("secret.com"));
    assert_eq!((asked(), setup.log(1).await.len()), (vec!["secret.com".to_string()], 1));
    assert_eq!(setup.exchange_late(b"").await.unwrap(), b"", "an app can also leave without a word");
    assert_eq!(setup.log(1).await.len(), 1);

    // On other ports, the server may speak first.
    let server = Recorder::new().await;
    let setup = Setup::new("allow * *\n", Some(server.address), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work * secret.com").await.unwrap();
    assert_eq!(setup.exchange_late(&page("secret.com")).await.unwrap(), page("secret.com"));
    assert_eq!((asked(), server.received()), (vec!["secret.com".to_string()], vec![]), "nothing has gone there");
    assert_eq!(setup.exchange_late(&page("example.com")).await.unwrap(), page("example.com"));
    assert!(asked().is_empty());

    // An exception from a rule for every site.
    setup.change("proxy use work *").await.unwrap();
    setup.change("proxy use none * example.com").await.unwrap();
    assert_eq!(setup.exchange_late(&page("example.com")).await.unwrap(), page("example.com"));
    assert_eq!(asked(), ["[127, 0, 0, 1]"], "without a name, it is the address");
    assert_eq!(server.received(), [page("example.com"), page("example.com")]);
}

/// A silent app gets connected through a proxy as well.
#[tokio::test]
async fn a_server_behind_a_proxy_can_speak_first() {
    for kind in ["http", "https"] {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let setup = Setup::new("allow * *\n", Some("203.0.113.7:25".parse().unwrap()), &[]).await;
        let address = proxy.local_addr().unwrap();
        setup.change(&format!("proxy add work {kind}://{address}")).await.unwrap();
        setup.change("proxy use work *").await.unwrap();
        let serve = async || {
            let mut stream = BufReader::new(proxy.accept().await.unwrap().0);
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") {
                stream.read_line(&mut request).await.unwrap();
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
            (stream, request.lines().next().unwrap().to_string())
        };
        let mut app = setup.connect().await;
        let (mut server, request) = serve().await;
        assert_eq!(request, "CONNECT 203.0.113.7:25 HTTP/1.1");
        server.write_all(b"220 ready").await.unwrap();
        let mut greeting = [0; 9];
        app.read_exact(&mut greeting).await.unwrap();
        assert_eq!(&greeting, b"220 ready", "{kind}");

        // Or the app does.
        let mut app = setup.connect().await;
        let (mut server, _) = serve().await;
        app.write_all(&page("example.com")).await.unwrap();
        let mut received = vec![0; page("example.com").len()];
        server.read_exact(&mut received).await.unwrap();
        assert_eq!(received, page("example.com"), "{kind}");
    }
}

/// Otherwise, someone would think that it is in use.
#[tokio::test]
async fn nothing_connects_directly_if_the_proxy_does_not_work() {
    let direct = echo_server().await;
    let setup = Setup::new("allow * *\n", Some(direct), &[]).await;
    let unused = Unused::new();
    let closed = unused.address().port();
    setup.change(&format!("proxy add work http://me:secret@127.0.0.1:{closed}")).await.unwrap();
    setup.change("proxy use work /usr/bin/curl").await.unwrap();
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    let log = || setup.mac.log.lock().unwrap().join("\n");
    let problem = format!("an app can't use its proxy (curl, work: nothing answers at 127.0.0.1:{closed})");
    assert!(log().contains(&problem) && !log().contains("secret"), "{}", log());
    assert_eq!(setup.activity().await.problems, [format!("the proxy work: nothing answers at 127.0.0.1:{closed}")]);

    fs::write(setup.rules.with_extension("proxies"), "").unwrap();
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert!(log().contains("an app can't use its proxy (curl, work: it isn't there any more)"), "{}", log());
    let is_private = |problem: &String| ["curl", "work", "127.0.0.1"].iter().any(|text| problem.contains(text));
    assert!(!setup.mac.problems.lock().unwrap().iter().any(is_private), "a report has these");

    let (port, _) = socks_proxy().await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
    assert_eq!(setup.activity().await.problems, [""; 0], "it works again");
}

/// Such as Tor, or `ssh -D`. Its own connections would go in circles, and the apps' data would count twice.
#[tokio::test]
async fn a_proxy_on_this_mac_connects_directly() {
    let (port, asked) = socks_proxy().await;
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work *").await.unwrap();
    let tor = Server { process: 7, app: "/opt/tor".parse().unwrap() };
    setup.mac.servers.lock().unwrap().insert(port, tor);
    let connect = async |app: &'static str, processes: &[i32]| {
        (*setup.mac.app.lock().unwrap(), *setup.mac.processes.lock().unwrap()) = (app, processes.to_vec());
        assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
        asked.lock().unwrap().drain(..).count()
    };
    assert_eq!(connect("/opt/tor", &[7, 2]).await, 0);
    assert_eq!(connect("/opt/tor-helper", &[8, 7, 2]).await, 0, "a program that it has started");
    assert_eq!(connect("/opt/tor", &[9, 2]).await, 0, "it can have several processes");
    assert_eq!(connect("/opt/torrent", &[10, 2]).await, 1);
    let used = || async {
        let data = setup.activity().await.data;
        data.iter().map(|data| (data.app.to_string(), data.today)).collect::<Vec<_>>()
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while used().await.len() < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The one that isn't the proxy has loaded something for itself, as another `ssh` does.
    assert_eq!(used().await, [("/opt/tor".to_string(), 10), ("/opt/torrent".to_string(), 10)]);

    // Its name only says where it is once it has answered.
    *setup.mac.addresses.lock().unwrap() = vec![Ipv4Addr::LOCALHOST.into()];
    setup.change(&format!("proxy add work socks5://my-mac.local:{port}")).await.unwrap();
    assert_eq!(connect("/usr/bin/curl", &[10]).await, 1);
    assert_eq!(connect("/opt/tor", &[7]).await, 0);
}

/// As for every other host, Doorman doesn't wait for an address that doesn't answer.
#[tokio::test]
async fn a_proxy_can_have_several_addresses() {
    let silent = SilentServer::new();
    let listener = listen_beside(silent.address.port()).await;
    let addresses = vec![silent.address.ip(), listener.local_addr().unwrap().ip()];
    let (port, asked) = socks(listener);
    let unused = Unused::new();
    let setup = Setup::new("allow * *\n", Some(unused.address()), &[]).await;
    *setup.mac.addresses.lock().unwrap() = addresses;
    setup.change(&format!("proxy add work socks5://proxy.example.com:{port}")).await.unwrap();
    setup.change("proxy use work *").await.unwrap();
    let start = Instant::now();
    assert_eq!(exchange(setup.connect().await, &page("a.example")).await.unwrap(), page("a.example"));
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    assert_eq!(*asked.lock().unwrap(), ["a.example"]);

    setup.mac.addresses.lock().unwrap().clear();
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    let problem = "the proxy work: nobody knows the address of proxy.example.com";
    assert_eq!(setup.activity().await.problems, [problem]);
}

/// Its open connections, its calls, and Doorman's look for the icons of the sites.
#[tokio::test]
async fn nothing_goes_around_a_proxy() {
    let (port, _) = socks_proxy().await;
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.mac.sockets.lock().unwrap().insert(CALL.local.port(), "/usr/bin/curl");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let nearby = Flow { remote: "192.168.1.9:37145".parse().unwrap(), counts: false, ..call(2, 50_001, 100) };
    setup.mac.sockets.lock().unwrap().insert(50_001, "/usr/bin/curl");
    setup.set_flows(&[call(1, CALL.local.port(), 100), nearby]);
    let older = older("/usr/bin/curl", 50_002, "203.0.113.9:443");
    *setup.mac.older_connections.lock().unwrap() = Some(vec![older.clone()]);
    let mut open = setup.connect().await;
    open.write_all(&page("www.facebook.com")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    setup.wait_for_stopped(&[]).await;

    setup.change("proxy use work /usr/bin/curl").await.unwrap();
    let mut rest = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(3), open.read_to_end(&mut rest)).await.expect("it ends soon");
    assert!(end.is_err(), "so that the app connects again");
    setup.wait_for_stopped(&[CALL.local.port(), older.local.port()]).await; // the own network needs no proxy
    exchange(setup.connect().await, &page("www.facebook.com")).await.unwrap();
    assert_eq!(setup.icon("www.facebook.com").await, b"");
    assert!(!setup.mac.log.lock().unwrap().iter().any(|line| line.starts_with("asked for")));
    setup.change("proxy forget /usr/bin/curl").await.unwrap();
    assert!(setup.icon("www.facebook.com").await.starts_with(&[0x89]), "now it may look");
}

/// Such as a browser that uses the proxy in System Settings. It names a site, but connects to that proxy.
#[tokio::test]
async fn an_app_can_have_a_proxy_of_its_own() {
    let (port, asked) = socks_proxy().await;
    let setup = Setup::new("allow * *\n", Some("203.0.113.7:8080".parse().unwrap()), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work *").await.unwrap();
    for request in ["CONNECT www.example.com:443", "GET http://www.example.com/page", "GET /page"] {
        let request = format!("{request} HTTP/1.1\r\nHost: www.example.com\r\n\r\n");
        assert_eq!(exchange(setup.connect().await, request.as_bytes()).await.unwrap(), request.as_bytes());
    }
    assert_eq!(*asked.lock().unwrap(), ["[203, 0, 113, 7]", "[203, 0, 113, 7]", "www.example.com"]);
}

/// In companies, the proxy of the browser is often the same one.
#[tokio::test]
async fn what_leads_to_a_proxy_does_not_go_through_it() {
    let (port, asked) = socks_proxy().await;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let setup = Setup::new("allow * *\n", Some(address), &[]).await;
    setup.change(&format!("proxy add work socks5://proxy.example.com:{port}")).await.unwrap();
    setup.change("proxy use work *").await.unwrap();
    *setup.mac.addresses.lock().unwrap() = vec![address.ip()];
    let ways = async || {
        let log = setup.log(1).await;
        log.iter().map(|line| line.proxy.is_some()).collect::<Vec<_>>()
    };
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap(), b"hello");
    assert_eq!(asked.lock().unwrap().drain(..).count(), 1, "Doorman doesn't know yet where it is");
    let mut browser = setup.connect().await;
    browser.write_all(&[5, 1, 0]).await.unwrap();
    let mut answer = [0; 2];
    browser.read_exact(&mut answer).await.unwrap();
    assert_eq!((answer, asked.lock().unwrap().len()), ([5, 0], 0));
    assert_eq!(ways().await, [true, false]);

    // With TLS, other sites can have the same address, such as those behind Cloudflare.
    let user = "d342d11e-d424-4583-b36e-524ab1f0afa4";
    setup.change(&format!("proxy add work vless://{user}@{address}?sni=proxy.example.com")).await.unwrap();
    for host in ["proxy.example.com", "www.example.com"] {
        let _ = exchange(setup.connect().await, &page(host)).await;
    }
    assert_eq!(ways().await, [true, false, false, true]);
}

/// `ssh -D` connects first, and only then it accepts connections.
#[tokio::test]
async fn the_connection_of_a_proxy_goes_on_when_it_begins_to_serve() {
    let (port, _) = socks_proxy().await;
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    setup.change("proxy use work /usr/bin/curl").await.unwrap();
    (*setup.mac.app.lock().unwrap(), *setup.mac.processes.lock().unwrap()) = ("/usr/bin/ssh", vec![7]);
    let mut tunnel = setup.connect().await;
    tunnel.write_all(b"hello").await.unwrap();
    setup.wait_for_usage(5, 5).await;
    setup.mac.servers.lock().unwrap().insert(port, Server { process: 7, app: "/usr/bin/ssh".parse().unwrap() });
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(exchange(tunnel, b" and what curl sends").await.unwrap(), b"hello and what curl sends");
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    setup.wait_for_usage(5, 5).await; // the rest has counted for curl
}

#[tokio::test]
async fn says_whether_a_proxy_works() {
    let (port, asked) = socks_proxy().await;
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let test = async |name: &str| {
        let (socket, name) = (setup.socket.clone(), name.parse().unwrap());
        spawn_blocking(move || Proxies::test(socket, &name)).await.unwrap().map_err(|error| error.to_string())
    };
    setup.change(&format!("proxy add work socks5://127.0.0.1:{port}")).await.unwrap();
    let ProxyTest { time, is_only_for_https } = test("work").await.unwrap();
    assert!(time < Duration::from_secs(5) && !is_only_for_https);
    assert_eq!(*asked.lock().unwrap(), ["captive.apple.com"]);
    // As in many companies.
    let strict = TcpListener::bind("127.0.0.1:0").await.unwrap();
    setup.change(&format!("proxy add office http://{}", strict.local_addr().unwrap())).await.unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = strict.accept().await.unwrap();
            let mut request = [0; 1_000];
            let length = stream.read(&mut request).await.unwrap();
            let is_https = String::from_utf8_lossy(&request[..length]).starts_with("CONNECT captive.apple.com:443 ");
            let answer = if is_https { "200 OK" } else { "403 Forbidden" };
            stream.write_all(format!("HTTP/1.1 {answer}\r\n\r\n").as_bytes()).await.unwrap();
        }
    });
    assert!(test("office").await.unwrap().is_only_for_https);
    let unused = Unused::new();
    let closed = unused.address().port();
    setup.change(&format!("proxy add home socks5://127.0.0.1:{closed}")).await.unwrap();
    assert_eq!(test("home").await.unwrap_err(), format!("nothing answers at 127.0.0.1:{closed}"));
    assert_eq!(test("other").await.unwrap_err(), "there is no proxy other");
}

/// It doesn't say so. It only closes the connection, or shows a web page as if it were a usual server.
#[tokio::test]
async fn says_that_a_vless_server_may_not_know_the_user() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    for answer in ["", "HTTP/1.1 400 Bad Request\r\n\r\n<html>Bad Request</html>"] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let _ = stream.read(&mut [0; 1_000]).await;
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        setup.change(&format!("proxy add home vless://d342d11e-d424-4583-b36e-524ab1f0afa4@{address}")).await.unwrap();
        let socket = setup.socket.clone();
        let result = spawn_blocking(move || Proxies::test(socket, &"home".parse().unwrap())).await.unwrap();
        assert_eq!(result.unwrap_err().to_string(), "it has closed the connection. Is the user ID right?");
    }
}

/// Each byte counts twice here, because the server sends everything back.
#[tokio::test]
async fn a_limit_warns_first_and_then_blocks() {
    let setup = Setup::new("allow * *\nlimit 1 KB a day\n", Some(echo_server().await), &[]).await;
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    for (bytes, expected) in [
        (390, &[][..]),
        (15, &["Doorman: The profile Default has used 815 B of 1 KB today"]),
        (100, &["Doorman: The profile Default has reached its limit of 1 KB a day"]),
    ] {
        exchange(setup.connect().await, &vec![7; bytes]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        assert_eq!(setup.mac.open_notices(), expected, "each takes the place of the one before");
    }
    assert_eq!(open.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    let limit = setup.activity().await.limits.remove(0);
    assert!((1_010..1_020).contains(&limit.used) && limit.limit.bytes == 1_000, "{limit:?}");

    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    assert!(setup.mac.open_notices().is_empty(), "it isn't true any more");
    assert_eq!(setup.mac.notices().len(), 2);
}

/// The other sites go on. Each byte counts twice, because the server sends everything back.
#[tokio::test]
async fn a_limit_can_be_for_one_site() {
    let rules = "allow * *\nlimit site:youtube.com 20 KB a day\nlimit *.other.example 1 MB a day\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let send = async |host: &str, bytes: usize| {
        let mut request = format!("POST / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes();
        request.resize(bytes, 7);
        exchange(setup.connect().await, &request).await.is_ok()
    };
    assert!(send("rr3---sn-a.googlevideo.com", 6_000).await && send("www.youtube.com", 2_500).await);
    assert!(send("www.example.com", 50_000).await && send("a.other.example", 5_000).await);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let used: Vec<String> =
        setup.activity().await.limits.iter().map(|usage| format!("{} {}", usage.part, usage.used)).collect();
    assert_eq!(used, ["site:youtube.com 17000", "*.other.example 10000"]);
    assert_eq!(setup.mac.notices(), ["Doorman: YouTube has used 17 KB of 20 KB today"]);

    assert!(send("www.youtube.com", 2_000).await);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let last = setup.mac.notices().pop();
    assert_eq!(last.as_deref(), Some("Doorman: YouTube has reached its limit of 20 KB a day"));
    assert!(!send("rr3---sn-a.googlevideo.com", 100).await && !send("www.youtube.com", 100).await);
    assert!(send("www.example.com", 100).await && send("a.other.example", 100).await);

    setup.firewall.save();
    let setup = setup.restart().await;
    tokio::time::sleep(Duration::from_millis(200)).await; // it looks at the limits once a second, from the start on
    assert!(!setup.reaches("www.youtube.com").await, "it remembers what was used");
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(setup.reaches("www.youtube.com").await, "the next day has a limit of its own");
}

/// Its helpers count for it, and other apps go on. Each byte counts twice, because the server sends everything back.
#[tokio::test]
async fn a_limit_can_be_for_one_app() {
    const CHAT: &str = "/Applications/My Chat.app/Contents/MacOS/Chat";
    const HELPER: &str = "/Applications/My Chat.app/Contents/Helpers/Media";
    let rules = "allow * *\n\
        limit /Applications/My Chat.app * 20 KB a day\n\
        limit /Applications/My Chat.app site:youtube.com 1 MB a day\n\
        limit site:youtube.com 2 MB a day\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let send = async |setup: &Setup, app: &'static str, host: &str, bytes: usize| {
        *setup.mac.app.lock().unwrap() = app;
        let mut request = format!("POST / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes();
        request.resize(bytes, 7);
        exchange(setup.connect().await, &request).await.is_ok()
    };
    let used = async |setup: &Setup| {
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        setup.activity().await.limits.iter().map(|usage| usage.used).collect::<Vec<u64>>()
    };
    assert!(send(&setup, CHAT, "www.example.com", 6_000).await && send(&setup, HELPER, "www.youtube.com", 2_500).await);
    assert!(send(&setup, "/usr/bin/curl", "www.youtube.com", 50_000).await);
    assert_eq!(used(&setup).await, [17_000, 5_000, 105_000]);
    assert_eq!(setup.mac.notices(), ["Doorman: My Chat has used 17 KB of 20 KB today"]);

    assert!(send(&setup, CHAT, "www.example.com", 2_000).await);
    assert_eq!(used(&setup).await, [21_000, 5_000, 105_000]);
    let last = setup.mac.notices().pop();
    assert_eq!(last.as_deref(), Some("Doorman: My Chat has reached its limit of 20 KB a day"));
    for (app, host) in [(CHAT, "www.example.com"), (HELPER, "www.youtube.com"), (CHAT, "example.net")] {
        assert!(!send(&setup, app, host, 100).await, "{app} {host}");
    }
    assert!(send(&setup, "/usr/bin/curl", "www.example.com", 100).await, "other apps go on");

    setup.firewall.save();
    let setup = setup.restart().await;
    assert_eq!(used(&setup).await, [21_000, 5_000, 105_000], "it remembers what was used");
    assert!(!send(&setup, CHAT, "www.example.com", 100).await);
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    assert_eq!(used(&setup).await, [0, 0, 0]);
    assert!(send(&setup, CHAT, "www.example.com", 100).await, "the next day has a limit of its own");
}

/// A limit of a site ends like any other.
#[tokio::test]
async fn a_limit_of_a_site_can_count_from_a_moment_on_and_end() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    assert!(setup.reaches("www.example.com").await);
    setup.wait_for_usage(82, 82).await;
    let limit = "1 KB for 1 h".parse::<NewLimit>().unwrap().starting(*setup.mac.now.lock().unwrap());
    let part: Part = "*.example.com".parse().unwrap();
    RulesFile::new(&setup.rules).change(|rules| rules.set_limit(&part, Some(limit))).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(setup.activity().await.limits, [LimitUse { part: part.clone(), used: 0, limit }]);
    let mut news = setup.news().await;
    *setup.mac.now.lock().unwrap() = limit.until.unwrap();
    let ended = timeout(Duration::from_secs(5), news.recv()).await.unwrap().unwrap();
    assert_eq!(ended, News::LimitEnded(LimitEnded(LimitUse { part, used: 0, limit })));
    assert_eq!(setup.rules(), "allow * *\n");
}

/// Like a package of mobile data. What the profile has used before doesn't count.
#[tokio::test]
async fn a_limit_can_count_from_a_moment_on_and_end() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    setup.wait_for_usage(2_000, 2_000).await;
    let new: NewLimit = "1 KB for 1 h".parse().unwrap();
    let limit = new.starting(*setup.mac.now.lock().unwrap());
    RulesFile::new(&setup.rules).change(|rules| rules.set_limit(&Part::EVERYTHING, Some(limit))).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(setup.activity().await.limits, [LimitUse { part: Part::EVERYTHING, used: 0, limit }]);

    exchange(setup.connect().await, &[7; 100]).await.unwrap();
    setup.wait_for_usage(2_200, 2_200).await;
    assert_eq!(setup.activity().await.limits.remove(0).used, 200);
    exchange(setup.connect().await, &[7; 450]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    let notices = setup.mac.notices();
    assert_eq!(notices.last().unwrap(), "Doorman: The profile Default has reached its limit of 1 KB");

    let mut news = setup.news().await;
    *setup.mac.now.lock().unwrap() = limit.until.unwrap();
    let ended = timeout(Duration::from_secs(5), news.recv()).await.unwrap().unwrap();
    assert_eq!(ended, News::LimitEnded(LimitEnded(LimitUse { part: Part::EVERYTHING, used: 1_100, limit })));
    assert_eq!(setup.rules(), "allow * *\n");
    exchange(setup.connect().await, b"hello").await.unwrap();
}

/// On the first day, it counts from the moment on. Then each day counts as a whole.
#[tokio::test]
async fn a_limit_for_each_day_starts_with_what_comes_after_it() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    setup.wait_for_usage(2_000, 2_000).await;
    let limit = "1 KB a day".parse::<NewLimit>().unwrap().starting(*setup.mac.now.lock().unwrap());
    RulesFile::new(&setup.rules).change(|rules| rules.set_limit(&Part::EVERYTHING, Some(limit))).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    exchange(setup.connect().await, &[7; 100]).await.unwrap();
    setup.wait_for_usage(2_200, 2_200).await;
    assert_eq!(setup.activity().await.limits.remove(0).used, 200);

    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    exchange(setup.connect().await, &[7; 50]).await.unwrap();
    setup.wait_for_usage(100, 100).await;
    assert_eq!(setup.activity().await.limits.remove(0).used, 100);
}

#[tokio::test]
async fn what_counts_for_a_limit_survives_a_restart_and_a_mistake_in_the_rules() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let limit = "1 KB for 1 h".parse::<NewLimit>().unwrap().starting(*setup.mac.now.lock().unwrap());
    RulesFile::new(&setup.rules).change(|rules| rules.set_limit(&Part::EVERYTHING, Some(limit))).unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    exchange(setup.connect().await, &[7; 100]).await.unwrap();
    setup.wait_for_usage(200, 200).await;
    let rules = setup.rules();
    for text in ["alow * *\n", &rules] {
        fs::write(&setup.rules, text).unwrap();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
    }
    assert_eq!(setup.activity().await.limits, [LimitUse { part: Part::EVERYTHING, used: 200, limit }]);
    setup.firewall.save();
    assert_eq!(setup.restart().await.activity().await.limits, [LimitUse { part: Part::EVERYTHING, used: 200, limit }]);
}

#[tokio::test]
async fn a_profile_counts_only_its_own_data() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let (profiles, travel) = (Profiles::new(&setup.rules), "Travel".parse().unwrap());
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    setup.wait_for_usage(2_000, 2_000).await;
    profiles.add(&travel, Kind::BlockList).unwrap();
    profiles
        .rules(&travel)
        .unwrap()
        .change(|rules| rules.set_limit(&Part::EVERYTHING, Some("1 KB a month".parse().unwrap())))
        .unwrap();
    profiles.switch_to(&travel).unwrap();
    exchange(setup.connect().await, &[7; 100]).await.unwrap();
    setup.wait_for_usage(2_200, 2_200).await;
    assert_eq!(setup.activity().await.limits.remove(0).used, 200);
    setup.firewall.save();
    assert_eq!(setup.restart().await.activity().await.limits.remove(0).used, 200, "a restart changes nothing");
}

#[tokio::test]
async fn the_count_survives_a_restart() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    setup.wait_for_usage(2_000, 2_000).await;
    setup.firewall.save();
    let setup = setup.restart().await;
    setup.wait_for_usage(2_000, 2_000).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    setup.wait_for_usage(4_000, 4_000).await;
}

#[tokio::test]
async fn remembers_the_data_of_each_day_for_a_year() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let days = [(2025, 12, 20), (2026, 1, 31), (2027, 1, 31)];
    for (count, (year, month, day)) in days.into_iter().enumerate() {
        *setup.mac.now.lock().unwrap() = on(Day { year, month, day });
        exchange(setup.connect().await, &vec![7; 10 * (count + 1)]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1_100)).await;
    }
    let socket = setup.socket.clone();
    let history = spawn_blocking(move || DayUse::read(socket, 366)).await.unwrap().unwrap();
    let lines: Vec<String> = history.iter().map(ToString::to_string).collect();
    assert_eq!(lines, ["2026-01-31 40 /usr/bin/curl", "2027-01-31 60 /usr/bin/curl"]);
    assert_eq!(fs::read_dir(&setup.usage).unwrap().filter(|entry| entry.as_ref().unwrap().path().is_file()).count(), 2);
}

#[tokio::test]
async fn logs_each_connection_with_its_details() {
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(echo_server().await), &[]).await;
    let address = setup.mac.server.unwrap();
    exchange(setup.connect().await, b"GET /api?secret HTTP/1.1\r\nHost: example.com\r\n\r\n").await.unwrap(); // 47 bytes
    assert!(exchange(setup.connect().await, b"GET / HTTP/1.1\r\nHost: x.ads.com\r\n\r\n").await.is_err());
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let lines: Vec<String> = setup.log(1).await.iter().map(|line| line.to_string().replace('\t', " ")).collect();
    let expected = [
        format!("2027-01-31 12:00:00 0 allow /usr/bin/curl /bin/zsh example.com {address} /api 47 47 Apple - - - 0"),
        format!("2027-01-31 12:00:00 0 block /usr/bin/curl /bin/zsh x.ads.com {address} / 0 0 Apple - - - 0"),
        format!("2027-01-31 12:00:00 0+ allow /usr/bin/curl /bin/zsh - {address} - 5 0 Apple - - - 0"),
    ];
    assert_eq!(lines, expected);
}

/// Sends so many bytes to whoever connects, and then keeps the connection open.
async fn download_server(bytes: usize) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut open = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(&vec![7; bytes]).await.unwrap();
            open.push(stream);
        }
    });
    address
}

/// Over the last five seconds.
#[tokio::test]
async fn measures_how_fast_an_app_downloads_now() {
    let setup = Setup::new("allow * *\n", Some(download_server(3_000_000).await), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    app.read_exact(&mut vec![0; 3_000_000]).await.unwrap();
    let speed = async || setup.log(1).await.remove(0).speed;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(speed().await, 600_000);
    tokio::time::sleep(Duration::from_millis(5_500)).await;
    assert_eq!(speed().await, 0);
}

/// A page that stays open says now and then that it's still there.
#[tokio::test]
async fn only_the_seconds_of_a_download_count() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.read_exact(&mut [0; 5]).await.unwrap(); // an end with something unread is an error
        for _ in 0..2 {
            stream.write_all(&[7; 1_000_000]).await.unwrap();
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_millis(300)).await;
                stream.write_all(b"alive").await.unwrap();
            }
        }
    });
    let setup = Setup::new("allow * *\n", Some(server), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    app.read_exact(&mut vec![0; 2_000_100]).await.unwrap();
    let line = setup.log(1).await.remove(0);
    assert!((5..=7).contains(&line.seconds) && line.received == 2_000_100, "{line}");
    // Each half can fall on the border of two seconds.
    assert!((2..=4).contains(&line.download_seconds.unwrap()), "{line}");
}

/// Such as a large file. It costs the first 3 MB, but not the rest.
#[tokio::test]
async fn a_download_that_is_too_fast_is_blocked_for_a_while() {
    let rules = "allow * *\npause /usr/bin/curl * above 4 Mbit/s over 5 s for 30 min\n";
    let setup = Setup::new(rules, Some(download_server(3_000_000).await), &[]).await; // 4.8 Mbit/s over 5 seconds
    let mut news = setup.news().await;
    *setup.mac.now.lock().unwrap() = Moment { second: 10, ..on(LAST_OF_JANUARY) };
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    app.read_exact(&mut vec![0; 3_000_000]).await.unwrap();
    let end = timeout(Duration::from_secs(4), app.read(&mut [0; 8])).await;
    assert_eq!(end.expect("it ends").unwrap_err().kind(), ErrorKind::ConnectionReset);

    let blocked = "block /usr/bin/curl 127.0.0.1 until 2027-01-31 12:31\n"; // no less than half an hour
    assert_eq!(setup.rules(), format!("{rules}{blocked}"), "only the host that was too fast");
    assert_eq!(setup.connect().await.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    let News::Paused(paused) = news.recv().await.unwrap() else { panic!("it says so") };
    assert_eq!(paused.to_string(), "/usr/bin/curl 127.0.0.1 until 2027-01-31 12:31");

    *setup.mac.now.lock().unwrap() = Moment { minute: 31, ..on(LAST_OF_JANUARY) };
    setup.wait_for_rules(rules).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    assert!(app.read(&mut [0; 8]).await.unwrap() > 0, "it can connect again");
}

async fn downloads(setup: &Setup, host: &str) {
    let mut request = format!("POST / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes();
    request.resize(3_000_000, 7); // 4.8 Mbit/s over 5 seconds
    exchange(setup.connect().await, &request).await.unwrap();
}

#[tokio::test]
async fn a_pause_is_for_what_it_names() {
    let rules = "\
allow * *
pause /usr/bin/curl *.video.com above 4 Mbit/s over 5 s for 1 h
pause * b.example above 4 Mbit/s over 5 s for 1 h
pause * c.example above 5 Mbit/s over 5 s for 1 h
pause * d.example above 4 Mbit/s over 7 s for 1 h
pause * f.example above 7 Mbit/s over 3 s for 1 h
pause /usr/bin/nc e.example above 4 Mbit/s over 5 s for 1 h
";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    for host in ["x.video.com", "b.example", "c.example", "d.example", "e.example", "f.example"] {
        downloads(&setup, host).await;
    }
    let expected = [
        "block /usr/bin/curl *.video.com until 2027-01-31 13:00",
        "block /usr/bin/curl b.example until 2027-01-31 13:00",
        "block /usr/bin/curl f.example until 2027-01-31 13:00",
    ];
    let blocked = || -> BTreeSet<String> {
        setup.rules().lines().filter(|line| line.starts_with("block")).map(str::to_string).collect()
    };
    for _ in 0..50 {
        if blocked().len() >= expected.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(blocked().iter().eq(&expected), "{:?}", blocked());
}

/// Otherwise nobody could let one large file through. But a profile that asks has a rule for each site that someone
/// has allowed, and a pause has to stop those too.
#[tokio::test]
async fn only_a_permission_for_a_while_makes_an_exception_from_a_pause() {
    for (rule, exception, blocked) in [
        ("allow /usr/bin/curl x.video.com until 2027-01-31 12:30", true, ""),
        ("allow /usr/bin/curl *.video.com until 2027-01-31 12:30", true, ""),
        ("allow /usr/bin/curl x.video.com", false, "/usr/bin/curl x.video.com"),
        ("allow /usr/bin/curl *.video.com", false, "/usr/bin/curl *.video.com"),
        ("allow /usr/bin/curl * until 2027-01-31 12:30", false, "/usr/bin/curl *.video.com"),
        ("allow /usr/bin/curl *", false, "/usr/bin/curl *.video.com"),
    ] {
        let rules = format!("block * *\n{rule}\npause * *.video.com above 4 Mbit/s over 5 s for 1 h\n");
        let setup = Setup::new(&rules, Some(echo_server().await), &[]).await;
        downloads(&setup, "x.video.com").await;
        if exception {
            tokio::time::sleep(Duration::from_millis(1_200)).await; // time enough for a pause
            assert_eq!(setup.rules(), rules);
        } else {
            setup.wait_for_rules(&format!("{rules}block {blocked} until 2027-01-31 13:00\n")).await;
        }
        assert_eq!(setup.reaches("x.video.com").await, exception, "{rule}");
    }
}

/// An app can use many connections for one file.
#[tokio::test]
async fn the_connections_to_a_host_share_their_speed() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let head = |host: &str| format!("POST / HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes();
    for host in ["a.example", "b.example", "a.example"] {
        let mut request = head(host);
        request.resize(1_000_000, 7);
        exchange(setup.connect().await, &request).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let lines = summarize(setup.log(1).await);
    let both = lines.iter().find(|line| line.count == 2).unwrap();
    let Downloaded { bytes, seconds, most } = both.downloaded;
    assert!([1_000_000, 2_000_000].contains(&(bytes / seconds)), "in one second, or in two: {both:?}");
    assert!((900_000..=2_000_000).contains(&most), "both together: {both:?}");
}

/// A download that is fast for a moment has a high maximum, also if it is slow for the rest of the time.
#[tokio::test]
async fn the_log_has_the_fastest_second() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        for bytes in [3_000_000, 100_000] {
            stream.write_all(&vec![7; bytes]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(2_100)).await;
        }
    });
    let setup = Setup::new("allow * *\n", Some(server), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    app.read_exact(&mut vec![0; 3_100_000]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    let line = setup.log(1).await.remove(0);
    // A second can begin in the middle of the first part, and takes longer on a busy computer.
    assert!((1_000_000..=3_000_000).contains(&line.max_speed), "{line:?}");
    let average = line.received / line.download_seconds.unwrap();
    assert!(line.max_speed > average, "{average} in {line:?}");
}

/// The highest speed of today begins at zero.
#[tokio::test]
async fn the_last_second_of_a_day_belongs_to_that_day() {
    let setup = Setup::new("allow * *\n", Some(download_server(50_000).await), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    app.read_exact(&mut [0; 50_000]).await.unwrap();
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    let expected = [(31, 50_000, true), (1, 0, false)];
    let mut days = Vec::new();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log = setup.log(2).await;
        days = log.iter().map(|line| (line.start.day.day, line.received, line.max_speed > 0)).collect();
        if days == expected {
            return;
        }
    }
    panic!("expected {expected:?}, got {days:?}");
}

/// A program that keeps one connection open for weeks is worth knowing about.
#[tokio::test]
async fn the_log_survives_a_restart_with_the_open_connections() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    let mut open = setup.connect().await;
    open.write_all(b"hi").await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    setup.firewall.save();
    let log = setup.restart().await.log(1).await;
    assert_eq!(log.iter().map(|line| (line.is_open, line.sent)).collect::<Vec<_>>(), [(false, 5), (false, 2)]);
}

/// The window shows both numbers. Each day counts on its own, also for a connection that is open over midnight.
#[tokio::test]
async fn the_log_and_the_data_use_agree() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut from_app, mut to_app) = stream.split();
                let _ = tokio::io::copy(&mut from_app, &mut to_app).await;
            });
        }
    });
    let setup = Setup::new("allow * *\n", Some(server), &[]).await;
    exchange(setup.connect().await, &[7; 1_000]).await.unwrap();
    let mut open = setup.connect().await;
    let mut send = async |bytes: usize| {
        open.write_all(&vec![7; bytes]).await.unwrap();
        open.read_exact(&mut vec![0; bytes]).await.unwrap();
    };
    send(50_000).await;
    setup.wait_for_usage(102_000, 102_000).await;
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY.next());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    send(300).await;
    setup.wait_for_usage(600, 600).await;

    let lines = async |days: u32| -> Vec<(u8, u64, u64, bool)> {
        let log = setup.log(days).await;
        log.iter().map(|line| (line.start.day.day, line.sent, line.received, line.is_open)).collect()
    };
    assert_eq!(lines(1).await, [(1, 300, 300, true)]);
    let both = [(31, 1_000, 1_000, false), (31, 50_000, 50_000, false), (1, 300, 300, true)];
    assert_eq!(lines(2).await, both);
}

/// The line of a connection in the log.
fn log_line(start: &str) -> String {
    format!("{start}\t0\tallow\t/usr/bin/curl\t-\ta.example\t1.2.3.4:443\t-\t0\t0\n")
}

impl Setup {
    /// Writes a log with so many lines for each of these days, such as `2027-01-02`.
    fn write_log(&self, days: &[&str], lines: usize) {
        let folder = self.usage.join("connections");
        fs::create_dir_all(&folder).unwrap();
        for day in days {
            fs::write(folder.join(day), log_line(&format!("{day} 12:00:00")).repeat(lines)).unwrap();
        }
    }

    /// The days that a folder has something of, and only those.
    fn days_in(&self, folder: &str) -> String {
        let files = fs::read_dir(self.usage.join(folder)).unwrap().map(|file| file.unwrap().path());
        let names =
            files.filter(|path| path.is_file()).map(|path| path.file_name().unwrap().to_str().unwrap().to_string());
        let mut days: Vec<String> = names.filter(|name| name.parse::<Day>().is_ok()).collect();
        days.sort();
        days.join(" ")
    }

    async fn keep_log(&self, what: &str) {
        LogLimit::change(&self.rules, what.parse().unwrap()).unwrap();
        tokio::time::sleep(Duration::from_millis(1_300)).await;
    }

    async fn go_to(&self, moment: &str) {
        *self.mac.now.lock().unwrap() = moment.parse().unwrap();
        tokio::time::sleep(Duration::from_millis(1_300)).await;
    }

    async fn log_size(&self) -> LogSize {
        let socket = self.socket.clone();
        spawn_blocking(move || LogSize::read(socket)).await.unwrap().unwrap()
    }
}

/// A page asks only for the days that someone looks at. The firewall sends a large day in parts.
#[tokio::test]
async fn the_log_has_any_days_that_are_kept() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    assert_eq!(setup.log_size().await, LogSize::default());
    setup.keep_log("forever").await;
    setup.write_log(&["2025-06-01", "2027-01-20", "2027-01-31"], 1);
    setup.write_log(&["2027-01-21"], 10_000); // 0.8 MB
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let count = async |days: &str| {
        let log = setup.log_of(days.parse().unwrap()).await;
        let days: BTreeSet<String> = log.iter().map(|line| line.start.day.to_string()).collect();
        (log.len(), days.into_iter().collect::<Vec<_>>().join(" "))
    };
    let of = |lines: usize, days: &str| (lines, days.to_string());
    assert_eq!(count("1").await, of(2, "2027-01-31"), "with the one that is open");
    assert_eq!(count("2027-01-31").await, of(2, "2027-01-31"));
    assert_eq!(count("2027-01-21").await, of(10_000, "2027-01-21"), "without it");
    assert_eq!(count("2027-01-20 to 2027-01-21").await, of(10_001, "2027-01-20 2027-01-21"));
    assert_eq!(count("2025-01-01 to 2026-12-31").await, of(1, "2025-06-01"));
    assert_eq!(count("4000000000").await, of(10_004, "2025-06-01 2027-01-20 2027-01-21 2027-01-31"), "everything");
}

/// Otherwise it would grow without end. Whoever approves another limit has read what that deletes.
#[tokio::test]
async fn the_log_has_a_limit_of_time_or_of_size() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    assert_eq!(setup.log_size().await, LogSize::default());
    let days: Vec<String> = (1..=31).map(|day| format!("2027-01-{day:02}")).collect();
    let days: Vec<&str> = days.iter().map(String::as_str).collect();
    setup.write_log(&days, 5_000); // 0.4 MB each
    setup.keep_log("7 days").await;
    assert_eq!(setup.days_in("connections"), days[24..].join(" "));
    setup.keep_log("1 MB").await;
    assert_eq!(setup.days_in("connections"), days[29..].join(" "), "the oldest go first");
    assert_eq!(setup.log_size().await.0.iter().map(|(day, _)| day.day).collect::<Vec<_>>(), [30, 31]);
    setup.write_log(&[days[30]], 20_000);
    setup.keep_log("2 MB").await;
    setup.keep_log("1 MB").await;
    let text = fs::read_to_string(setup.usage.join("connections/2027-01-31")).unwrap();
    let line = log_line("2027-01-31 12:00:00");
    assert!((400_000..500_001).contains(&text.len()) && text == line.repeat(text.len() / line.len()), "whole lines");
    assert_eq!(setup.log_size().await, LogSize(vec![("2027-01-31".parse().unwrap(), text.len() as u64)]));

    // An hour isn't a whole day, so only a part of the day goes.
    let lines: String =
        ["00:30", "10:55", "11:05", "11:59"].map(|time| log_line(&format!("2027-01-31 {time}:00"))).concat();
    fs::write(setup.usage.join("connections/2027-01-31"), &lines).unwrap();
    setup.keep_log("1 hour").await;
    assert_eq!(setup.log(1).await.iter().map(|line| line.start.minute).collect::<Vec<_>>(), [5, 59]);
}

/// The first time, people have a day to choose another limit, or to save the connections.
#[tokio::test]
async fn connections_go_a_day_after_a_notification() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.write_log(&["2027-01-02", "2027-01-03", "2027-01-31"], 1); // the first is 29 days old
    setup.go_to("2027-02-01 09:00:00").await;
    assert!(setup.days_in("connections").starts_with("2027-01-02"), "nobody was there yet: they can log in later");
    let mut news = setup.news().await;
    let next = async |news: &mut mpsc::UnboundedReceiver<News>| {
        timeout(Duration::from_secs(3), news.recv()).await.ok().flatten()
    };
    let tomorrow = |day: &str| Some(News::Log(LogNotice::Tomorrow(day.parse().unwrap())));
    assert_eq!(next(&mut news).await, tomorrow("2027-01-02"), "at once, and not only the next minute");
    setup.go_to("2027-02-01 23:00:00").await;
    assert!(setup.days_in("connections").starts_with("2027-01-02"), "they have the whole day");
    setup.go_to("2027-02-02 09:00:00").await;
    assert_eq!(setup.days_in("connections"), "2027-01-31", "30 days are over for both now");
    setup.write_log(&["2027-01-04"], 1);
    setup.go_to("2027-02-03 09:00:00").await;
    assert_eq!(setup.days_in("connections"), "2027-01-31");
    let restarted = setup.restart().await;
    let mut later_news = restarted.news().await;
    assert!(next(&mut news).await.is_none() && next(&mut later_news).await.is_none(), "it isn't one for each day");

    restarted.keep_log("90 days").await;
    restarted.keep_log("4 days").await; // approved, so the 31st of January is still there, and nothing goes now
    assert_eq!(next(&mut later_news).await, tomorrow("2027-01-31"), "but it is another choice");
}

/// It isn't in the app, so that it can change. Nothing asks for it until someone wants to send a mail.
#[tokio::test]
async fn reads_the_mail_address_for_reports_when_someone_needs_it() {
    let setup = Setup::new("block * *\n", None, &[]).await;
    let asked = || setup.mac.log.lock().unwrap().iter().filter(|line| line.contains(REPORT_ADDRESS)).count();
    let read = async |text| {
        *setup.mac.report_address.lock().unwrap() = text;
        let socket = setup.socket.clone();
        spawn_blocking(move || MailAddress::read(socket)).await.unwrap()
    };
    assert_eq!(asked(), 0);
    assert_eq!(read("reports@example.com\n").await.unwrap().to_string(), "reports@example.com");
    for wrong in ["", "404: Not Found", "a@example.com\nb@example.com"] {
        assert!(read(wrong).await.is_err(), "{wrong}");
    }
    assert_eq!((asked(), setup.mac.problems.lock().unwrap().len()), (4, 3));
}

/// Some apps try several ways at once, and give up on all but one. That is no problem of the firewall.
#[tokio::test]
async fn an_app_can_close_its_connection_at_once() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    *setup.mac.app.lock().unwrap() = "";
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert!(setup.mac.problems.lock().unwrap().is_empty() && setup.log(1).await.is_empty());

    let setup = Setup::new("allow * *\n", None, &[]).await;
    assert!(exchange(setup.connect().await, b"hello").await.is_err());
    assert_eq!(*setup.mac.problems.lock().unwrap(), ["can't tell which app has connected: no such process"]);
}

/// A person sends it to someone else, so it says nothing about what they do.
#[tokio::test]
async fn a_report_has_problems_without_the_details() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    exchange(setup.connect().await, b"hello").await.unwrap();
    fs::write(&setup.rules, "allow * *\nblok /Applications/Secret.app secret.example\n").unwrap();
    exchange(setup.connect().await, b"hello").await.expect("the rules from before still apply");
    let problems = setup.mac.problems.lock().unwrap().join("\n");
    assert!(problems.contains("line 2") && !problems.to_lowercase().contains("secret"), "{problems}");
    assert!(setup.mac.log.lock().unwrap().iter().any(|line| line.contains("secret.example")));
}

/// Such as on a Mac without the icon in the menu bar.
#[tokio::test]
async fn connections_go_a_week_later_if_nobody_sees_notifications() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    setup.write_log(&["2027-01-02", "2027-01-31"], 1);
    for (moment, expected) in [
        ("2027-02-10 09:00:00", "2027-01-02 2027-01-31"), // it was off until now
        ("2027-02-16 09:00:00", "2027-01-02 2027-01-31"),
        ("2027-02-17 09:00:00", "2027-01-31"),
    ] {
        setup.go_to(moment).await;
        assert_eq!(setup.days_in("connections"), expected, "{moment}");
    }
}

#[tokio::test]
async fn a_notification_says_that_the_log_is_almost_full() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    setup.write_log(&["2027-01-31"], 5_000);
    let size = setup.log_size().await.bytes();
    setup.keep_log("0.4 MB").await;
    let expected = News::Log(LogNotice::AlmostFull { size, limit: 400_000 });
    assert_eq!(timeout(Duration::from_secs(3), news.recv()).await.unwrap(), Some(expected));
    setup.write_log(&["2027-01-31"], 5_010);
    setup.go_to("2027-02-01 00:01:00").await;
    assert!(timeout(Duration::from_secs(1), news.recv()).await.is_err(), "once is enough");
}

/// Whoever wants to keep everything gets the data use of all years too. Only a full disk is a reason to say something.
#[tokio::test]
async fn nothing_goes_if_someone_wants_to_keep_everything() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    setup.keep_log("forever").await;
    setup.write_log(&["2024-01-01", "2027-01-31"], 1);
    for folder in ["", "places"] {
        fs::create_dir_all(setup.usage.join(folder)).unwrap();
        fs::write(setup.usage.join(folder).join("2024-01-01"), "").unwrap();
    }
    setup.go_to("2027-02-01 09:00:00").await;
    let has_all = |setup: &Setup| {
        ["connections", "", "places"].iter().all(|folder| setup.days_in(folder).starts_with("2024-01-01"))
    };
    assert!(has_all(&setup));
    assert!(
        timeout(Duration::from_millis(500), news.recv()).await.is_err(),
        "nothing goes, so there is nothing to say"
    );
    setup.mac.free_space.store(4_200_000_000, Ordering::Relaxed);
    setup.go_to("2027-02-02 09:00:00").await;
    let size = setup.log_size().await.bytes();
    let expected = News::Log(LogNotice::DiskAlmostFull { free: 4_200_000_000, size });
    assert_eq!(timeout(Duration::from_secs(3), news.recv()).await.unwrap(), Some(expected));
    setup.go_to("2027-02-03 09:00:00").await;
    assert!(timeout(Duration::from_millis(500), news.recv()).await.is_err() && has_all(&setup), "once");

    setup.keep_log("1 year").await;
    assert_eq!(
        ["connections", "places"].map(|folder| setup.days_in(folder)),
        ["2027-01-31", ""],
        "until they choose again"
    );
    assert!(!setup.days_in("").contains("2024"));
}

#[tokio::test]
async fn each_day_and_each_month_starts_at_zero() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let set_day = |day| *setup.mac.now.lock().unwrap() = on(Day { day, ..LAST_OF_JANUARY });
    set_day(30);
    let mut app = setup.connect().await; // stays open all the time
    app.write_all(&[7; 1_000]).await.unwrap();
    setup.wait_for_usage(1_000, 1_000).await;
    set_day(31);
    setup.wait_for_usage(0, 1_000).await;
    app.write_all(&[7; 500]).await.unwrap();
    setup.wait_for_usage(500, 1_500).await;
    *setup.mac.now.lock().unwrap() = on(Day { year: 2027, month: 2, day: 1 });
    app.write_all(&[7; 20]).await.unwrap();
    setup.wait_for_usage(20, 20).await;

    // The date goes back when someone travels west. That day goes on where it ended.
    *setup.mac.now.lock().unwrap() = on(LAST_OF_JANUARY);
    setup.wait_for_usage(500, 1_500).await;
}

#[tokio::test]
async fn a_failed_server_looks_like_a_failure_to_the_app() {
    let unused = Unused::new();
    let setup = Setup::new("allow * *\n", Some(unused.address()), &[]).await;
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap_err().kind(), ErrorKind::ConnectionReset);

    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    server.accept().await.unwrap().0.set_zero_linger().unwrap();
    assert_eq!(app.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
}

#[tokio::test]
async fn an_app_that_gives_up_looks_the_same_to_the_server() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let mut app = setup.connect().await;
    app.write_all(b"hello").await.unwrap();
    let (mut stream, _) = server.accept().await.unwrap();
    stream.read_exact(&mut [0; 5]).await.unwrap();
    app.set_zero_linger().unwrap();
    drop(app);
    assert_eq!(stream.read(&mut [0; 8]).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
}

/// Linux gives the loopback interface all of 127.0.0.0/8. macOS has only 127.0.0.1.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn connects_from_the_address_the_app_chose() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Setup::new("allow * *\n", Some(server.local_addr().unwrap()), &[]).await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.9:0".parse().unwrap()).unwrap();
    let mut app = socket.connect(setup.address).await.unwrap();
    app.write_all(b"hello").await.unwrap();
    assert_eq!(server.accept().await.unwrap().1.ip().to_string(), "127.0.0.9");
}

#[tokio::test]
async fn an_app_that_cannot_be_identified_is_refused_and_the_log_says_why() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    assert_eq!(exchange(setup.connect().await, b"hello").await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    let log = setup.mac.log.lock().unwrap();
    assert!(log[0].contains("no such process"), "{log:?}");
}

/// It comes from the site itself. Doorman contacts none that someone has blocked, or that no app uses.
#[tokio::test]
async fn an_icon_is_only_for_a_site_that_an_app_may_use() {
    let setup = Setup::new("allow * *\nblock * *.ads.com\n", Some(echo_server().await), &[]).await;
    let icon = async |host: &str| {
        let (site, socket) = (Site::of(&host.parse().unwrap()), setup.socket.clone());
        spawn_blocking(move || site.icon(socket)).await.unwrap()
    };
    let questions = || {
        let mut log = setup.mac.log.lock().unwrap();
        log.extract_if(.., |line| line.starts_with("asked for")).collect::<Vec<_>>()
    };
    assert!(!setup.reaches("x.ads.com").await && setup.reaches("static.xx.fbcdn.net").await);
    assert_eq!((icon("example.com").await, icon("x.ads.com").await), (None, None));
    assert_eq!(questions(), Vec::<String>::new());

    let image = |address: &str| Some([&[0x89][..], format!("PNG {address}").as_bytes()].concat());
    let facebook = image("https://www.facebook.com/favicon.ico");
    assert_eq!(icon("www.facebook.com").await, facebook);
    assert_eq!(icon("static.xx.fbcdn.net").await, facebook, "it is the same site");
    assert_eq!(questions(), ["asked for https://www.facebook.com/favicon.ico"], "Doorman keeps it");

    for host in ["header.example", "tracker.example"] {
        assert!(setup.reaches(host).await);
    }
    assert_eq!(icon("header.example").await, image("https://cdn.example.net/a.png"));
    let header = ["/favicon.ico", "/"].map(|path| format!("asked for https://header.example{path}"));
    assert_eq!(questions(), [&header[..], &["asked for https://cdn.example.net/a.png".to_string()]].concat());
    assert_eq!((icon("tracker.example").await, icon("tracker.example").await), (None, None));
    let questions = questions();
    assert!(!questions.iter().any(|line| line.contains("ads.com")), "that is blocked: {questions:?}");
    assert_eq!(questions.len(), 4, "with www, too, and then it doesn't ask again soon: {questions:?}");
    assert!(setup.reaches("down.example").await);
    assert_eq!((icon("down.example").await, icon("down.example").await), (None, None));
    let log = setup.mac.log.lock().unwrap();
    assert_eq!(log.iter().filter(|line| line.contains("asked for https://down.example")).count(), 1, "nor then");
}

/// Icons say which sites someone has visited.
#[tokio::test]
async fn an_icon_stays_as_long_as_the_log() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    assert!(setup.reaches("www.facebook.com").await);
    let icon = setup.icon("www.facebook.com").await;
    assert!(!icon.is_empty());

    let setup = setup.restart().await;
    assert_eq!(setup.icon("www.facebook.com").await, icon, "no app has been there since, but Doorman has it");
    assert_eq!(setup.icon("www.example.com").await, b"", "it doesn't look for others then");

    let file = fs::read_dir(setup.usage.join("icons")).unwrap().next().unwrap().unwrap().path();
    let two_days = Duration::from_secs(2 * 24 * 60 * 60);
    fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - two_days).unwrap();
    LogLimit::change(&setup.rules, KeepLog::days(1)).unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!file.exists());
}

/// Who runs these tests. On a Mac, that is a user.
#[cfg(unix)]
fn own_user() -> u32 {
    // SAFETY: this only returns a number.
    unsafe { libc::geteuid() }
}

/// On Windows, it is the session where someone has signed in.
#[cfg(windows)]
fn own_user() -> u32 {
    let mut session = 0;
    // SAFETY: Windows fills the number.
    let result =
        unsafe { windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut session) };
    assert_ne!(result, 0);
    session
}

/// Whoever asks for it, and however.
#[tokio::test]
async fn every_change_needs_an_approval() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    assert_eq!(setup.restrict("block /usr/bin/curl").await.unwrap_err(), "cancelled, so nothing has changed");
    assert_eq!(setup.rules(), "allow * *\n");
    let (user, question) = setup.mac.questions.lock().unwrap().remove(0);
    assert_eq!(user, Some(own_user()), "whoever has asked for it");
    let expected = "block curl (/usr/bin/curl) everywhere\n\nAsked by claude, Terminal";
    assert_eq!(question, Question { text: expected.to_string(), list: None });

    let problem = setup.change("block /usr/bin/curl").await.unwrap_err();
    assert_eq!(problem, "Someone has just said no. Ask them what they want instead.");
    assert!(setup.questions().is_empty(), "a program can't wear anyone out");
    let from_app = async |senders: &[[u32; 8]], words: &str| {
        *setup.mac.senders.lock().unwrap() = senders.iter().copied().collect();
        setup.change(words).await
    };
    let (app, other) = ([1; 8], [2; 8]);
    assert_eq!(from_app(&[app, app], "block /usr/bin/curl").await.unwrap(), "");
    assert_eq!(setup.questions(), ["block curl (/usr/bin/curl) everywhere"], "a person has clicked in Doorman's app");
    assert_eq!(setup.rules(), "allow * *\nblock /usr/bin/curl *\n");
    assert!(!setup.reaches("example.com").await);
    assert!(from_app(&[app, other], "off").await.is_err(), "that is another program now");

    for (words, question) in [
        ("limit Default 1 GB a day", "limit the profile “Default” to 1 GB a day"),
        (
            "add-profile Travel allow-list",
            "add the profile “Travel”, in which only the apps that you allow can connect",
        ),
        ("profile Travel", "use the profile “Travel”"),
        ("profile Default", "use the profile “Default”"),
        ("remove-profile Travel", "remove the profile “Travel” with its rules"),
        ("add-blocklist Gambling", "block what is on the list “Gambling”"),
        ("slow streaming to 1.1 Mbit/s", "slow down the videos of all streaming sites to 1.1 Mbit/s"),
        (
            "add-ai-app /Applications/Chat.app",
            "let every program, and so an AI, block or slow down Chat without asking you",
        ),
        ("off", "turn itself off, so that every app can connect"),
    ] {
        assert_eq!(from_app(&[app, app], words).await.unwrap(), "", "{words}");
        assert_eq!(setup.questions(), [question]);
    }
    assert!(setup.reaches("example.com").await, "at once");
    let limit = "1 GB a day".parse::<NewLimit>().unwrap().starting(*setup.mac.now.lock().unwrap());
    let rules = format!("allow * *\nblock /usr/bin/curl *\nlimit {limit}\nslow streaming to 1.1 Mbit/s\n");
    assert_eq!(setup.rules(), rules);

    for (words, problem) in [
        ("status", "This changes nothing."),
        ("--rules /etc/sudoers block /usr/bin/nc", "Only root may change other rules than those in force."),
        ("remove /usr/bin/none", "there is no rule for /usr/bin/none *"),
    ] {
        assert_eq!(from_app(&[app, app], words).await.unwrap_err(), problem);
    }
}

/// It would do nothing, except take away the rule that still counts.
#[tokio::test]
async fn nobody_is_asked_about_a_rule_that_is_over() {
    let rules = "allow /usr/bin/curl a.org until 2027-02-01 10:00\n";
    let setup = Setup::new(rules, None, &[]).await;
    fs::write(setup.rules.with_extension("ai-apps"), "/usr/bin/env\n").unwrap(); // an AI may restrict it
    for command in ["allow /usr/bin/curl a.org until 2020-01-01 10:00", "block /usr/bin/env until 2020-01-01 10:00"] {
        let problem = setup.change(command).await.unwrap_err();
        assert_eq!(problem, "That time is over already, so choose a later one.", "{command}");
    }
    assert_eq!((setup.questions(), setup.rules().as_str()), (Vec::new(), rules));
}

/// Such as one that macOS has started, or that has just ended. It must not look like Doorman itself.
#[tokio::test]
async fn a_program_that_nobody_knows_is_not_doorman() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    *setup.mac.started_by.lock().unwrap() = Some(String::new());
    assert!(setup.restrict("off").await.is_err());
    let expected = "turn itself off, so that every app can connect\n\nAsked by a program without a name";
    assert_eq!(setup.questions(), [expected]);
    let problem = setup.change("off").await.unwrap_err();
    assert_eq!(problem, "Someone has just said no. Ask them what they want instead.");
}

/// It is only about programs that ask, and not about someone who changes their mind.
#[tokio::test]
async fn a_no_to_doormans_own_app_keeps_nobody_waiting() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    setup.mac.says_no.store(true, Ordering::Relaxed);
    *setup.mac.senders.lock().unwrap() = [[1; 8]; 2].into();
    assert_eq!(setup.change("off").await.unwrap_err(), "cancelled, so nothing has changed");
    setup.mac.says_no.store(false, Ordering::Relaxed);
    assert_eq!(setup.change("block /usr/bin/env").await, Ok(String::new()));
}

/// So an AI needs one approval for all that it sets up.
#[tokio::test]
async fn several_changes_need_one_approval() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let steps = "do 'block /usr/bin/curl' 'add-profile Travel block-list' 'profile Travel'";
    assert_eq!(setup.change(steps).await.unwrap(), "");
    let [question] = &setup.questions()[..] else { panic!("there were several") };
    assert!(question.starts_with("make these 3 changes:\n1. block curl (/usr/bin/curl) everywhere\n2. "), "{question}");
    assert!(Profiles::new(&setup.rules).current().unwrap().to_string() == "Travel");
}

/// Two questions at once would be confusing, and a program could hide its own behind another one.
#[tokio::test]
async fn doorman_asks_one_question_at_a_time() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    setup.mac.thinks.store(true, Ordering::Relaxed);
    let first = setup.change("block /usr/bin/curl");
    let second = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let result = setup.change("block /usr/bin/nc").await;
        setup.mac.thinks.store(false, Ordering::Relaxed);
        result
    };
    let (first, second) = tokio::join!(first, second);
    assert_eq!(second.unwrap_err(), "Doorman waits for another approval. Answer that first.");
    assert_eq!((first, setup.rules().as_str()), (Ok(String::new()), "allow * *\nblock /usr/bin/curl *\n"));
}

/// Such as when someone stops the command, or an AI has waited long enough. Nobody should approve it after that.
#[tokio::test]
async fn a_question_goes_away_with_the_program_that_asks() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    setup.mac.thinks.store(true, Ordering::Relaxed);
    let socket = setup.socket.clone();
    let ask = move || {
        let mut program = std::io::BufReader::new(LocalStream::connect(socket).unwrap());
        program.get_mut().write_all(b"change word=block&word=/usr/bin/curl\n").unwrap();
        let mut code = String::new();
        program.read_line(&mut code).unwrap();
        program.get_mut().write_all(code.trim_start_matches("repeat ").as_bytes()).unwrap();
        program
    };
    let program = spawn_blocking(ask).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(setup.questions(), ["block curl (/usr/bin/curl) everywhere\n\nAsked by claude, Terminal"]);
    spawn_blocking(move || drop(program)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    setup.mac.thinks.store(false, Ordering::Relaxed);
    assert_eq!(setup.rules(), "allow * *\n");
    assert_eq!(setup.change("block /usr/bin/env").await, Ok(String::new()), "nobody has said no");
    assert_eq!(setup.rules(), "allow * *\nblock /usr/bin/env *\n");
}

/// For a command. The paths of Windows have backslashes.
fn quoted(file: &Path) -> String {
    command_line::quote(&file.display().to_string()).into_owned()
}

/// The file could change between the question and the import, and Doorman reads as root.
#[tokio::test]
async fn an_imported_list_is_the_one_that_was_approved() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let file = setup.usage.with_extension("list");
    fs::write(&file, "ads.example.com\ntrack.example.com\n").unwrap();
    setup.mac.thinks.store(true, Ordering::Relaxed);
    let import = format!("import-blocklist 'My ads' {}", quoted(&file));
    let other = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        fs::write(&file, "*.com\n").unwrap();
        setup.mac.thinks.store(false, Ordering::Relaxed);
    };
    let (result, ()) = tokio::join!(setup.change(&import), other);
    assert_eq!(result.unwrap(), "My ads: 2 entries\n");
    let question = setup.questions().remove(0);
    assert!(question.starts_with("block the 2 entries of the list “My ads”: ads.example.com and track.example.com"));
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("ads.example.com").await && setup.reaches("example.com").await);
    fs::remove_file(file).unwrap();
}

/// Someone reads what changes, and can go back.
#[tokio::test]
async fn a_saved_state_takes_the_place_of_the_present_one() {
    let setup = Setup::new("allow * *\nblock * ads.com\n", Some(echo_server().await), &[]).await;
    setup.change("add-profile Work ask").await.unwrap();
    setup.change("schedule off 2027-01-31 11:00-13:00").await.unwrap();
    let file = setup.usage.with_extension("state");
    let state = || Snapshot::of(&setup.rules, None, on(LAST_OF_JANUARY)).unwrap().to_string();
    let first = state();
    fs::write(&file, &first).unwrap();
    setup.change("reset rules").await.unwrap();
    assert!(setup.reaches("ads.com").await);
    setup.questions();

    let import = format!("import {}", quoted(&file));
    let saved = Snapshots::of_mac(&setup.rules);
    let answer = setup.change(&import).await.unwrap();
    let copy = saved.list().remove(0).1;
    assert_eq!(answer, format!("What was there before is saved. To go back: doorman import {}\n", quoted(&copy)));
    let questions = setup.questions();
    let question = questions.last().unwrap();
    assert!(question.starts_with("load the state from today "), "{question}");
    assert!(question.contains("block every app at ads.com, in the profile “Default”"), "{question}");
    assert!(question.ends_with("\n\nAsked by claude, Terminal"), "{question}");
    assert_eq!(state(), first);
    let copy: Snapshot = read_text(&copy).unwrap().parse().unwrap();
    assert_eq!(copy.settings, Some(Settings::load(&user_folder())), "the command has sent those of its user");

    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(Profiles::new(&setup.rules).is_off(), "it is the time for that");
    *setup.mac.now.lock().unwrap() = Moment { hour: 14, ..on(LAST_OF_JANUARY) };
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(!setup.reaches("ads.com").await && setup.reaches("example.com").await);

    setup.change("block /usr/bin/env").await.unwrap();
    let (before, count) = (state(), saved.list().len());
    assert_eq!(setup.restrict(&import).await, Err("cancelled, so nothing has changed".to_string()));
    assert_eq!((state(), saved.list().len()), (before, count), "nothing has to be saved then");
    fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn doorman_quits_once_someone_has_approved_it() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    assert!(setup.restrict("quit").await.is_err() && !setup.mac.has_quit.load(Ordering::Relaxed));
    let setup = Setup::new("allow * *\n", None, &[]).await;
    assert_eq!(setup.change("start").await, Ok(String::new()));
    assert!(setup.questions().is_empty(), "it runs already");
    assert_eq!(setup.change("quit").await, Ok(String::new()));
    assert!(setup.mac.has_quit.load(Ordering::Relaxed));
}

#[tokio::test]
async fn doorman_uninstalls_itself_once_someone_has_approved_it() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    assert!(setup.restrict("uninstall").await.is_err() && setup.mac.uninstalled.lock().unwrap().is_none());
    let setup = Setup::new("allow * *\n", None, &[]).await;
    let uninstalled = || *setup.mac.uninstalled.lock().unwrap();
    assert_eq!(setup.change("uninstall").await.unwrap(), uninstalled_text(false));
    assert_eq!((uninstalled(), setup.mac.has_quit.load(Ordering::Relaxed)), (Some(false), false));
    setup.change("uninstall everything").await.unwrap();
    assert_eq!(uninstalled(), Some(true));
}

/// That is how people remove an app. Without the question, the firewall would go on, and nothing would show it.
#[tokio::test]
async fn doorman_offers_to_remove_the_rest_when_its_app_is_in_the_trash() {
    let question = "uninstall the rest of itself, because its app is no longer in the Applications folder";
    let wait = async || tokio::time::sleep(Duration::from_millis(4_500)).await;
    let (yes, no) = (Setup::new("allow * *\n", None, &[]).await, Setup::new("allow * *\n", None, &[]).await);
    no.mac.says_no.store(true, Ordering::Relaxed);
    for setup in [&yes, &no] {
        setup.mac.is_app_gone.store(true, Ordering::Relaxed);
    }
    wait().await;
    assert_eq!((yes.questions(), *yes.mac.uninstalled.lock().unwrap()), (vec![question.to_string()], Some(false)));
    assert_eq!((no.questions(), *no.mac.uninstalled.lock().unwrap()), (vec![question.to_string()], None));

    no.mac.is_app_gone.store(false, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    no.mac.is_app_gone.store(true, Ordering::Relaxed);
    wait().await;
    assert!(no.questions().is_empty(), "no program can go on asking until someone gives in");
}

/// Someone who sits down at the Mac, or a program that can click, could answer an alert. That alone makes no rule.
#[tokio::test]
async fn an_answer_that_lasts_needs_an_approval() {
    let answer = |action, scope| Some(Answer { action, scope });
    let answers =
        [answer(Action::Allow, Scope::Host), answer(Action::Allow, Scope::Now), answer(Action::Allow, Scope::Host)];
    let setup = Setup::new("", Some(echo_server().await), &answers).await;
    setup.mac.says_no.store(true, Ordering::Relaxed);
    assert!(!setup.reaches("example.com").await, "it stays blocked this time");
    assert_eq!(
        (setup.rules().as_str(), setup.questions()),
        ("", vec!["allow curl (/usr/bin/curl) at example.com".to_string()])
    );
    assert!(setup.reaches("example.com").await && setup.questions().is_empty(), "only this time makes no rule");
    setup.mac.says_no.store(false, Ordering::Relaxed);
    assert!(setup.reaches("example.com").await);
    assert_eq!(setup.rules(), "allow /usr/bin/curl example.com\n");
}

/// The program that asks. Its changes only restrict an app that someone has chosen, and everyone hears of them.
#[tokio::test]
async fn an_ai_may_restrict_chosen_apps_without_a_password() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    let mut news = setup.news().await;
    let restrict = async |words: &str| setup.restrict(words).await;
    assert_eq!(restrict("block /usr/bin/curl").await.unwrap_err(), "cancelled, so nothing has changed");
    assert_eq!(setup.questions().len(), 1);
    AiApps::new(&setup.rules).add(&"/usr/bin/curl".parse().unwrap()).unwrap();
    assert!(setup.reaches("ads.example.com").await);
    let mut open = setup.connect().await;
    open.write_all(b"hello").await.unwrap();
    assert_eq!(restrict("block /usr/bin/curl ads.example.com").await, Ok(()));
    assert!(setup.questions().is_empty(), "someone has approved that when they chose the app");
    assert!(!setup.reaches("ads.example.com").await && setup.reaches("example.com").await);
    let News::ByAi(told) = news.recv().await.unwrap() else { panic!("another one") };
    assert_eq!((told.count, told.first.program().as_str()), (1, "claude"));
    assert_eq!(told.title(), "claude has restricted curl");
    assert_eq!(told.text(), "curl is blocked at ads.example.com. Click to see this or take it back.");

    assert_eq!(restrict("block /usr/bin/curl").await, Ok(()));
    assert!(open.read(&mut [0; 8]).await.is_err(), "open connections end too");
    for words in ["allow /usr/bin/curl", "remove /usr/bin/curl", "add-ai-app /usr/bin/nc", "undo block /usr/bin/nc *"] {
        assert!(restrict(words).await.is_err(), "{words}");
    }
    assert_eq!(restrict("undo all").await, Ok(()));
    assert_eq!(setup.rules(), "allow * *\n");
    assert_eq!(restrict("undo").await.unwrap_err(), "There is nothing to take back.");
}

/// Also if a rule for every app has allowed the host.
#[tokio::test]
async fn a_pause_for_an_app_leaves_the_others_alone() {
    let rules =
        "allow * *\nallow * cdn.example.com\npause /usr/bin/curl *.example.com above 0.1 Mbit/s over 5 s for 1 h\n";
    let setup = Setup::new(rules, Some(echo_server().await), &[]).await;
    let page = [&b"GET / HTTP/1.1\r\nHost: cdn.example.com\r\n\r\n"[..], &[7; 1_000_000]].concat();
    exchange(setup.connect().await, &page).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let rules = setup.rules();
    assert!(rules.contains("\nblock /usr/bin/curl cdn.example.com until "), "{rules}");
    assert!(!setup.reaches("cdn.example.com").await);
}

/// Then the app is back at once, rather than when the time is over.
#[tokio::test]
async fn taking_back_a_pause_ends_what_it_has_blocked() {
    let setup = Setup::new("allow * *\n", Some(echo_server().await), &[]).await;
    AiApps::new(&setup.rules).add(&"/usr/bin/curl".parse().unwrap()).unwrap();
    setup.restrict("pause /usr/bin/curl * above 0.1 Mbit/s over 5 s for 1 h").await.unwrap();
    let app = setup.connect().await;
    assert!(exchange(app, &vec![7; 1_000_000]).await.is_ok());
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let rules = setup.rules();
    assert!(rules.contains("\nblock /usr/bin/curl "), "it was too fast: {rules}");
    assert_eq!(setup.restrict("undo").await, Ok(()));
    assert_eq!(setup.rules(), "allow * *\n");
}

/// Even if an AI has set the same before.
#[tokio::test]
async fn nobody_takes_back_what_a_person_has_set() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    AiApps::new(&setup.rules).add(&"/usr/bin/curl".parse().unwrap()).unwrap();
    assert_eq!(setup.restrict("block /usr/bin/curl").await, Ok(()));
    let with_block = setup.rules();
    fs::write(&setup.rules, "allow * *\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    fs::write(&setup.rules, &with_block).unwrap();
    assert_eq!(setup.restrict("undo all").await.unwrap_err(), "There is nothing to take back.");
    assert_eq!(setup.rules(), with_block);
}

/// It says nothing about what is still there.
#[tokio::test]
async fn a_mistake_in_the_rules_loses_no_change_of_an_ai() {
    let setup = Setup::new("allow * *\n", None, &[]).await;
    AiApps::new(&setup.rules).add(&"/usr/bin/curl".parse().unwrap()).unwrap();
    assert_eq!(setup.restrict("block /usr/bin/curl").await, Ok(()));
    let rules = setup.rules();
    fs::write(&setup.rules, "alow * *\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let problem = setup.restrict("undo all").await.unwrap_err();
    assert!(problem.contains("line 1"), "{problem}");
    fs::write(&setup.rules, rules).unwrap();
    assert_eq!(setup.restrict("undo all").await, Ok(()));
    assert_eq!(setup.rules(), "allow * *\n");
}
