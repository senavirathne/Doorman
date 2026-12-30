use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::Hash;
use std::io::{self, ErrorKind, Read};
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream, split};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OnceCell, broadcast, watch};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep, timeout};

use crate::activity::Recent;
use crate::approval::Request;
use crate::blocklists::{Blocklists, Listed};
use crate::calls::CallServers;
use crate::connect::{connect, speaks};
use crate::connection_log::{ConnectionLog, Traffic};
use crate::data_use::Meter;
use crate::flows::OpenFlows;
use crate::icons::{Icons, host_of};
use crate::limit::Stage;
use crate::log_notice::LogNotices;
use crate::problem_report::READ_REPORT_ADDRESS;
use crate::requested_host::needs_the_rest;
use crate::reset::should_forget;
use crate::session::Session;
use crate::signer::{KnownSigners, Verdict};
use crate::system::{check_client, random, user_of};
use crate::throttle::{Pace, Throttle, Throttles};
use crate::tunnel::{PATIENCE, ServerStream, Target};
use crate::words::PC;
use crate::{
    Action, Activity, AiChanges, App, AppPath, Automatic, BlockedApps, ByAi, Changes, Choice, Command, Connection,
    Contact, Country, Day, Days, Destination, DirectRule, Download, End, Flow, Host, Hostname, Limit, LimitEnded,
    LimitUse, ListAddress, ListsInUse, LocalClient, LocalListener, LogLimit, LoggedConnection, MailAddress, Moment,
    News, NotChanged, OlderConnection, OwnLists, Part, Paused, Profiles, Protection, Proxies, Proxy, ProxyName,
    ProxyPlace, ProxyTest, Question, REPORT_ADDRESS, Reason, RecentConnection, Router, Rule, Rules, RulesFile, Signer,
    Site, Step, Stopped, StreamingSites, Undo, Warning, WayOut, http_path, http_request, icon_in_header, image_type,
    proxies_text, requested_host, uninstalled_text, without_details,
};

/// How long Doorman waits for an app to speak, until it connects to the server. In some protocols, such as SMTP, the server
/// speaks first.
const FIRST_BYTES_TIMEOUT: Duration = Duration::from_secs(1);
/// There, no server speaks first.
const WEB_PORTS: [u16; 4] = [80, 443, 8080, 8443];
/// macOS mostly needs some milliseconds to check a signature, but sometimes many seconds. Few connections depend on it.
const SIGNER_PATIENCE: Duration = Duration::from_secs(1);
const FIRST_BYTES_LIMIT: usize = 64 * 1024;
/// Enough to ask about every connection on a page of the window.
const MAX_REQUEST: u64 = 1024 * 1024;
/// Enough for the largest blocklists that someone imports.
const MAX_CHANGE: u64 = 64 * 1024 * 1024;
/// After someone has said no, other programs have to wait, so that they can't wear anyone out.
const REST_AFTER_NO: Duration = Duration::from_secs(20);
/// Apps rarely come alone, such as after a change of the profile. One message can be about all of them.
const GATHERING_TIME: Duration = Duration::from_secs(2);
/// The log of a whole month takes a while.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// How much of the data use a crash can lose.
const SAVE_INTERVAL: Duration = Duration::from_secs(60);
/// How many blocked apps can wait until someone hears of them.
const MAX_NEWS: usize = 1_000;
/// Accepting a connection most likely fails for lack of file descriptors, until other connections close.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// What the firewall needs from macOS or Windows.
pub trait System: Send + Sync + 'static {
    /// Connects to a server past Doorman itself, from one of this computer's own addresses, or from the usual one. The own
    /// address decides through which network the data goes, such as a VPN.
    fn connect(&self, from: Option<IpAddr>, to: SocketAddr) -> impl Future<Output = io::Result<TcpStream>> + Send;

    /// The network through which that goes, such as `en0`. None if there is no way.
    fn network(&self, from: Option<IpAddr>, to: SocketAddr) -> Option<String>;

    /// Who has signed the app. It can take many seconds to find out.
    fn signer(&self, origin: &Origin) -> Signer;

    /// Identifies the process that has last used the other end, if it is Doorman's own app.
    fn own_app(&self, client: &LocalClient) -> Option<[u32; 8]>;

    /// Shows an alert and waits for the answer. None if nobody answers, or once a rule has settled the question.
    fn ask(
        &self,
        connection: &Connection,
        origin: &Origin,
        signer: &Signer,
        is_settled: &dyn Fn() -> bool,
    ) -> Option<Answer>;

    /// Asks an administrator at this Mac to approve a change, with a fingerprint or the password, until that is over.
    /// Without a user, that is whoever is at the screen.
    fn approve(&self, user: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged>;

    /// Stops this program, and closes the door in the menu bar.
    fn quit(&self) -> io::Result<()>;

    /// Removes Doorman from this Mac, which also stops this program.
    fn uninstall(&self, everything: bool) -> io::Result<()>;

    /// Whether someone at the screen has moved Doorman's app away, such as to the Trash.
    fn is_app_gone(&self) -> bool;

    /// Asks whether an app may go on using its rules although somebody else has signed it now, or although macOS can't
    /// say who. None if nobody answers.
    fn ask_about_signer(&self, app: &AppPath, before: &Signer, now: &Signer) -> Option<Action>;

    /// Tells the person at the Mac something, without waiting. It stays until someone closes it, or until that is over.
    fn tell(&self, title: &str, text: &str, is_over: Box<dyn Fn() -> bool + Send>);

    fn log(&self, message: &str);

    /// For what shouldn't happen. A report of a problem has the latest of it without the details, so only those may say
    /// something about what someone does.
    fn log_problem(&self, problem: &str, details: &str);

    fn now(&self) -> Moment;

    /// The bytes that are left on the disk with Doorman's log.
    fn free_space(&self) -> io::Result<u64>;

    /// Those that connect this Mac to the internet. The one in use comes first.
    fn routers(&self) -> Vec<Router>;

    /// How this Mac reaches the internet now. None without a network.
    fn way_out(&self) -> Option<WayOut>;

    /// Whether any of the app's programs runs.
    fn is_running(&self, app: &AppPath) -> bool;

    /// Who asks at the other end: the program, unless it is the `doorman` command, and the scripts and
    /// programs that led to it, the nearest first. Empty if nobody knows.
    fn started_by(&self, client: &LocalClient) -> String;

    /// All addresses of a host, as apps get them.
    fn addresses(&self, host: &Hostname) -> io::Result<Vec<IpAddr>>;

    /// Whether this computer has the address itself.
    fn is_own_address(&self, address: IpAddr) -> bool;

    /// Gets a small file from the web, or a page up to the end of its header.
    fn page(&self, address: &str) -> io::Result<Vec<u8>>;

    /// What the apps exchange over UDP right now, such as in calls.
    fn flows(&self) -> io::Result<Vec<Flow>>;

    /// None if the app has closed its socket already.
    fn app_of(&self, flow: &Flow) -> Option<AppPath>;

    /// The ports that the app has open for UDP, wherever it sends to.
    fn udp_ports(&self, app: &AppPath) -> io::Result<BTreeSet<u16>>;

    /// The program on this Mac that accepts connections at this address.
    fn server_at(&self, address: SocketAddr) -> Option<Server>;

    /// Where a server is, as far as public records say.
    fn country(&self, address: IpAddr) -> Option<Country>;

    /// Connects to an address with TLS. The certificate has to be for the name.
    fn connect_tls(&self, address: SocketAddr, name: String) -> impl Future<Output = io::Result<DuplexStream>> + Send;

    /// Those that apps have opened while Doorman wasn't running, and that are still open.
    fn older_connections(&self) -> io::Result<Vec<OlderConnection>>;

    /// Asks a server for a blocklist, unless it still has the version that Doorman knows.
    fn download(&self, address: &ListAddress, known: Option<&str>) -> io::Result<Download>;
}

/// What the firewall does after its answer to a change.
enum Afterwards {
    GoOn,
    Quit,
    Uninstall { everything: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub app: AppPath,
    /// The programs and scripts that led to it, the nearest first. Empty if macOS started it.
    pub started_by: String,
    /// Its process, and those that led to it, the nearest first.
    pub processes: Vec<i32>,
    pub address: SocketAddr,
}

/// A running program that accepts connections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub process: i32,
    pub app: AppPath,
}

/// The answer to an alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub action: Action,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The connections that wait for this answer.
    Now,
    /// The app's connections to the same host, from now on.
    Host,
    /// All of the app's connections, from now on.
    Everything,
    /// All of the app's connections, for an hour.
    Hour,
    /// All of the app's connections, until it quits.
    Quit,
    /// All of the app's connections, until the Mac restarts.
    Restart,
}

impl Answer {
    /// The rule that remembers this answer about an app and a host. None if it's only for now.
    pub fn rule(self, app: &AppPath, host: &Host, now: Moment) -> Option<Rule> {
        let (host, until) = match self.scope {
            Scope::Now => return None,
            Scope::Host => (host.clone(), None),
            Scope::Everything => (Host::Any, None),
            Scope::Hour => (Host::Any, Some(End::At(Moment { second: 0, ..now.in_an_hour() }))),
            Scope::Quit => (Host::Any, Some(End::Quit)),
            Scope::Restart => (Host::Any, Some(End::Restart)),
        };
        let app = App::At(app.bundle());
        Some(Rule { action: self.action, app, destination: Destination { host, port: None }, until })
    }
}

/// Decides on connections by the rules, asks when no rule matches, and relays the allowed ones.
pub struct Firewall<S> {
    system: S,
    file: RulesFile,
    last_good: Mutex<Rules>,
    one_approval_at_a_time: tokio::sync::Mutex<()>,
    /// When someone has last said no to a program.
    last_no: Mutex<Option<Instant>>,
    one_alert_at_a_time: tokio::sync::Mutex<()>,
    questions: Questions<(AppPath, Destination), Action>,
    recent: Mutex<Recent>,
    meter: Mutex<Meter>,
    open_flows: Mutex<OpenFlows>,
    call_servers: Mutex<CallServers>,
    /// What goes past Doorman although its app is blocked. pf ends it.
    stopped: watch::Sender<Stopped>,
    proxies: Proxies,
    /// Where they have answered, which says whether they are on this Mac.
    proxy_addresses: Mutex<HashMap<ProxyName, Vec<SocketAddr>>>,
    /// Of those that didn't work the last time.
    proxy_problems: Mutex<BTreeMap<ProxyName, String>>,
    protection: Mutex<Protection>,
    session: Mutex<Session>,
    log: Mutex<ConnectionLog>,
    profiles: Profiles,
    automatic: Mutex<Automatic>,
    /// How far each limit is. Any site stands for all data.
    limit_stages: Arc<Mutex<HashMap<Part, Stage>>>,
    lists_in_use: ListsInUse,
    blocklists: Blocklists,
    signers: Mutex<KnownSigners>,
    throttles: Mutex<Throttles>,
    /// What programs have changed without an approval.
    ai_changes: Mutex<AiChanges>,
    streaming_sites: StreamingSites,
    /// Those addresses of them that are on.
    streaming_hosts: Mutex<Vec<Host>>,
    icons: Icons,
    icon_questions: Questions<Hostname, ()>,
    log_notices: LogNotices,
    news: broadcast::Sender<News>,
    /// The apps that the news of this day were about.
    told: Mutex<Told>,
    signer_questions: Questions<(AppPath, Signer), Action>,
    rule_changes: watch::Sender<()>,
    /// Whether a profile is in use.
    switch: watch::Sender<bool>,
}

/// How a connection gets to its server.
#[derive(Default)]
struct Way {
    /// None if directly.
    proxy: Option<ProxyName>,
    /// Whether a proxy on this Mac has opened it. Then it carries what has counted for the apps already.
    is_of_proxy: bool,
    /// Whether the app hasn't named its site yet, and that could lead to another way.
    depends_on_site: bool,
}

/// What the ways depend on.
struct Ways<'a> {
    rules: &'a Rules,
    /// Those in use, with their addresses as far as Doorman knows them.
    proxies: Vec<(Proxy, Vec<SocketAddr>)>,
    /// Those of them that are on this Mac, such as Tor.
    servers: Vec<Server>,
}

impl Ways<'_> {
    /// Whether the app is one of the proxies on this Mac.
    fn has(&self, app: &AppPath) -> bool {
        self.servers.iter().any(|server| server.app == *app)
    }

    fn lead_to_proxy(&self, connection: &Connection) -> bool {
        let leads_to = |(proxy, addresses): &(Proxy, Vec<SocketAddr>)| {
            addresses.contains(&connection.address) && proxy.is_wanted_by(connection)
        };
        self.proxies.iter().any(leads_to)
    }
}

/// Why a connection can't go on as it is.
enum Ended {
    /// With the list that is the reason.
    Blocked(Option<String>),
    /// The app connects again.
    OtherWay,
}

/// How a connection begins.
struct Beginning {
    /// What the app says first. Empty if it is silent.
    first_bytes: Vec<u8>,
    /// The host that it names.
    host: Option<Hostname>,
    /// Already connected if the app was silent at first, maybe through this proxy.
    server: Option<(Option<ProxyName>, ServerStream)>,
}

/// What the rules and lists say about a connection.
struct Decision {
    action: Action,
    /// The blocklist that is the reason for blocking it.
    list: Option<String>,
}

/// The questions that nobody has answered yet. Connections with the same question share the answer.
struct Questions<Question, Answer>(Mutex<HashMap<Question, Arc<OnceCell<Answer>>>>);

impl<Question: Clone + Eq + Hash, Answer: Copy> Questions<Question, Answer> {
    /// Only the first one that asks shows the alert.
    async fn ask(&self, question: Question, show_alert: impl Future<Output = Answer>) -> Answer {
        let answer = self.0.lock().unwrap().entry(question.clone()).or_default().clone();
        let ask = || async {
            let answer = show_alert.await;
            self.0.lock().unwrap().remove(&question);
            answer
        };
        *answer.get_or_init(ask).await
    }
}

impl<Question, Answer> Default for Questions<Question, Answer> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl From<Action> for Decision {
    fn from(action: Action) -> Self {
        Self { action, list: None }
    }
}

/// What Doorman has told people today, so that they hear of it once.
#[derive(Default)]
struct Told {
    day: Option<Day>,
    what: HashSet<String>,
}

impl Told {
    fn is_new(&mut self, today: Day, what: String) -> bool {
        if self.day != Some(today) {
            *self = Self { day: Some(today), what: HashSet::new() };
        }
        self.what.insert(what)
    }
}

impl<S: System> Firewall<S> {
    /// Keeps the data use and the log of connections in the folder.
    pub fn new(system: S, file: RulesFile, records: impl Into<PathBuf>) -> Self {
        let records = records.into();
        let log = Mutex::new(ConnectionLog::new(records.join("connections"), system.now().day));
        let signers = Mutex::new(KnownSigners::new(records.clone()));
        let (lists_in_use, own_lists) = (ListsInUse::new(file.path()), OwnLists::new(file.path()));
        if let Err(error) = own_lists.rename_older(&lists_in_use) {
            system.log_problem(&format!("can't rename an older blocklist: {error}"), "");
        }
        let (ai_changes, proxies) = (Mutex::new(AiChanges::new(file.path())), Proxies::new(file.path()));
        let streaming_sites = StreamingSites::new(file.path());
        let streaming_hosts = Mutex::new(streaming_sites.hosts().unwrap_or_default());
        let blocklists = Blocklists::new(records.join("blocklists"), own_lists);
        let told = Mutex::default();
        let (icons, log_notices) = (Icons::new(records.join("icons")), LogNotices::new(&records));
        let meter = Mutex::new(Meter::new(records, system.now().day));
        let profiles = Profiles::new(file.path());
        let automatic = Mutex::new(Automatic::new(Profiles::new(file.path())));
        let switch = watch::Sender::new(!profiles.is_off());
        Self {
            system,
            file,
            last_good: Mutex::default(),
            one_approval_at_a_time: tokio::sync::Mutex::default(),
            last_no: Mutex::default(),
            one_alert_at_a_time: tokio::sync::Mutex::default(),
            questions: Questions::default(),
            recent: Mutex::default(),
            meter,
            open_flows: Mutex::default(),
            call_servers: Mutex::default(),
            stopped: watch::Sender::default(),
            proxies,
            proxy_addresses: Mutex::default(),
            proxy_problems: Mutex::default(),
            protection: Mutex::default(),
            session: Mutex::default(),
            log,
            profiles,
            automatic,
            limit_stages: Arc::default(),
            lists_in_use,
            blocklists,
            signers,
            throttles: Mutex::default(),
            ai_changes,
            streaming_sites,
            streaming_hosts,
            icons,
            log_notices,
            icon_questions: Questions::default(),
            news: broadcast::Sender::new(MAX_NEWS),
            told,
            signer_questions: Questions::default(),
            rule_changes: watch::Sender::default(),
            switch,
        }
    }

    /// Whether a profile is in use, now and later. Without one, no connections should come here.
    pub fn switch(&self) -> watch::Receiver<bool> {
        self.switch.subscribe()
    }

    /// What pf has to stop, now and later.
    pub fn stopped(&self) -> watch::Receiver<Stopped> {
        self.stopped.subscribe()
    }

    fn is_on(&self) -> bool {
        *self.switch.borrow()
    }

    /// Handles every connection that the system redirects to the listener. The function finds out who has opened it, given
    /// the app's end.
    pub async fn guard(
        self: Arc<Self>,
        listener: TcpListener,
        origin: impl Fn(SocketAddr) -> io::Result<Option<Origin>> + Clone + Send + 'static,
    ) {
        loop {
            match listener.accept().await {
                Ok((app, app_end)) => {
                    let origin = origin.clone();
                    tokio::spawn(self.clone().handle(app, app_end, move || origin(app_end)));
                }
                Err(error) => {
                    self.system.log_problem(&format!("can't accept a connection: {error}"), "");
                    sleep(RETRY_INTERVAL).await;
                }
            }
        }
    }

    /// What has to happen to everything that doesn't come here, for a system where some of it doesn't. It needs the programs
    /// that run, because a rule can be for a whole folder.
    pub fn direct_rules(&self, programs: &[AppPath]) -> Vec<DirectRule> {
        if !self.is_on() {
            return Vec::new();
        }
        let rules = self.rules_in_force();
        // Those that a rule names can start at any time.
        let named = rules.iter().filter_map(|rule| match &rule.app {
            App::At(app) if app.is_program() && !programs.contains(app) => Some(app),
            _ => None,
        });
        let programs: Vec<AppPath> = programs.iter().chain(named).cloned().collect();
        let listed =
            programs.iter().filter(|program| self.blocklists.have_program(program)).cloned().collect::<Vec<_>>();
        rules.direct(&programs, &listed)
    }

    /// Whether that can be anything at all, whatever runs. It stays so until the rules change.
    pub fn restricts_direct(&self) -> bool {
        self.is_on() && (self.rules_in_force().restrict_direct() || self.blocklists.have_programs())
    }

    /// Tells about each change of what is allowed.
    pub fn rule_changes(&self) -> watch::Receiver<()> {
        self.rule_changes.subscribe()
    }

    /// The system has blocked something because of these.
    pub fn note_blocked(&self, app: AppPath, address: SocketAddr, is_call: bool) {
        self.note_stopped(&Connection { app, host: None, address, is_call }, None);
    }

    /// Answers `Activity::read` and the other functions that ask a running firewall.
    pub async fn answer_requests(self: Arc<Self>, mut listener: LocalListener) {
        loop {
            match listener.accept().await {
                Ok(client) => drop(tokio::spawn(self.clone().answer(client))),
                Err(_) => sleep(RETRY_INTERVAL).await,
            }
        }
    }

    async fn answer(self: Arc<Self>, client: LocalClient) -> io::Result<()> {
        let mut client = BufReader::new(client);
        let mut request = String::new();
        timeout(ANSWER_TIMEOUT, (&mut client).take(MAX_CHANGE).read_line(&mut request)).await??;
        check_client(client.get_ref())?;
        if request.trim_end() == "news" {
            return self.tell_news(client).await;
        }
        if let Some(change) = request.strip_prefix("change ") {
            return self.answer_change(&Request::decode(change.trim_end()), client).await;
        }
        if let Some(home) = request.strip_prefix("icon ") {
            let icon = timeout(ANSWER_TIMEOUT, self.icon(home.trim_end())).await?;
            return client.write_all(&icon).await;
        }
        if let Some(name) = request.strip_prefix("proxy ") {
            let answer = match self.test_proxy(name.trim_end()).await {
                Ok(ProxyTest { time, is_only_for_https: false }) => format!("works {}\n", time.as_millis()),
                Ok(ProxyTest { time, .. }) => format!("works-for-https {}\n", time.as_millis()),
                Err(problem) => format!("problem {problem}\n"),
            };
            return client.write_all(answer.as_bytes()).await;
        }
        if request.trim_end() == READ_REPORT_ADDRESS {
            let address = timeout(ANSWER_TIMEOUT, self.report_address()).await?;
            return client.write_all(address.as_bytes()).await;
        }
        timeout(ANSWER_TIMEOUT, self.answer_request(&request, client)).await?
    }

    /// Where someone can send a report as a mail, empty if Doorman can't find out. It only asks when someone wants to.
    async fn report_address(self: &Arc<Self>) -> String {
        let firewall = self.clone();
        let page = spawn_blocking(move || firewall.system.page(REPORT_ADDRESS)).await;
        let address = page.unwrap_or_else(|error| Err(io::Error::other(error))).and_then(|page| {
            let address = String::from_utf8_lossy(&page).parse::<MailAddress>();
            address.map_err(|_| io::Error::other("the file has something else"))
        });
        address.map(|address| address.to_string()).unwrap_or_else(|error| {
            self.system.log_problem(&format!("can't read the mail address for reports: {error}"), "");
            String::new()
        })
    }

    /// The icon of a site, empty without one. Doorman only fetches it for a site that an app was just allowed to contact.
    /// So it goes nowhere that someone has blocked, and nobody can send it anywhere.
    async fn icon(self: &Arc<Self>, home: &str) -> Vec<u8> {
        let Ok(home) = home.parse::<Hostname>() else { return Vec::new() };
        if let Some(icon) = self.icons.read(&home) {
            return icon;
        }
        let is_there = |recent: &RecentConnection| match &recent.rule.destination.host {
            Host::Name(host) => recent.rule.action == Action::Allow && Site::of(host).home == home,
            _ => false,
        };
        if !self.recent.lock().unwrap().list(self.system.now()).iter().any(is_there) {
            return Vec::new();
        }
        // Doorman would connect to the site directly.
        if self.rules_in_force().proxy_rules().any(|rule| rule.proxy.is_some()) {
            return Vec::new();
        }
        let (firewall, wanted) = (self.clone(), home.clone());
        let download = move || match firewall.find_icon(wanted.as_str()) {
            Ok(icon) => firewall.icons.save(&wanted, &icon.unwrap_or_default()),
            Err(error) => firewall.icons.save_failure(&wanted).and(Err(error)),
        };
        let download = async {
            let result = spawn_blocking(download).await.unwrap_or_else(|error| Err(io::Error::other(error)));
            if let Err(error) = result {
                self.system.log(&format!("can't get the icon of {home}: {error}"));
            }
        };
        self.icon_questions.ask(home.clone(), download).await;
        self.icons.read(&home).unwrap_or_default()
    }

    /// Most icons are at a usual address. Others are in the header of the page. None if the site has none.
    fn find_icon(&self, home: &str) -> io::Result<Option<Vec<u8>>> {
        let get = |address: &str| self.system.page(address).map(|bytes| image_type(&bytes).map(|_| bytes));
        let find = |host: &str| {
            let icon = get(&format!("https://{host}/favicon.ico"))?;
            if icon.is_some() {
                return Ok(icon);
            }
            let page = self.system.page(&format!("https://{host}/"))?;
            let address = icon_in_header(&String::from_utf8_lossy(&page), host);
            address.filter(|address| !self.is_blocked_for_all(address)).map_or(Ok(None), |address| get(&address))
        };
        let icon = find(home)?;
        if icon.is_some() || home.starts_with("www.") {
            return Ok(icon);
        }
        find(&format!("www.{home}")).or(Ok(None)) // that name may not exist
    }

    /// Whether a list or a rule for every app names the host of an address.
    fn is_blocked_for_all(&self, address: &str) -> bool {
        let Some(host) = host_of(address) else { return true };
        let (Ok(app), address) = ("/usr/bin/curl".parse(), SocketAddr::from(([0, 0, 0, 0], 443))) else { return true };
        let connection = Connection { app, host: Some(host), address, is_call: false };
        let is_listed = self.blocklists.find(&connection, None).is_some();
        let rules = self.last_good.lock().unwrap();
        let blocks = |rule: &Rule| {
            let names_host = rule.app == App::Any && rule.destination.host != Host::Any;
            rule.action == Action::Block && names_host && rule.matches(&connection)
        };
        is_listed || rules.iter().any(blocks)
    }

    /// Makes a change once someone has approved it.
    async fn answer_change(self: &Arc<Self>, request: &Request, mut client: BufReader<LocalClient>) -> io::Result<()> {
        // A program could send its request and then turn into Doorman's app. It couldn't repeat a code as that app.
        let sender = self.system.own_app(client.get_ref());
        let code = random_code();
        client.write_all(format!("repeat {code}\n").as_bytes()).await?;
        let mut repeated = String::new();
        let mut answer = (&mut client).take(code.len() as u64 + 1);
        timeout(ANSWER_TIMEOUT, answer.read_line(&mut repeated)).await??;
        let is_same = sender.is_some() && sender == self.system.own_app(client.get_ref());
        let is_own_app = is_same && repeated.trim_end() == code;
        let program = || match self.system.started_by(client.get_ref()) {
            program if program.is_empty() => "a program without a name".to_string(),
            program => program,
        };
        let by = (!is_own_app).then(program);
        let user = user_of(client.get_ref())?;
        let has_left = Arc::new(AtomicBool::new(false));
        let mut change = pin!(self.change(request, user, by.as_deref(), &has_left));
        let result = tokio::select! {
            result = &mut change => result,
            _ = client.read_u8() => {
                has_left.store(true, Ordering::Relaxed); // so the question goes away
                change.await
            }
        };
        let answer = match &result {
            Ok((text, _)) => format!("done\n{text}"),
            Err(NotChanged::Cancelled) => "cancelled\n".to_string(),
            Err(problem) => format!("problem\n{problem}\n"),
        };
        client.write_all(answer.as_bytes()).await?;
        client.shutdown().await?;
        let end = match result {
            Ok((_, Afterwards::Quit)) => self.system.quit(),
            Ok((_, Afterwards::Uninstall { everything })) => self.system.uninstall(everything),
            _ => Ok(()),
        };
        end.inspect_err(|error| self.system.log_problem(&format!("can't end: {error}"), ""))
    }

    /// Returns what there is to say, and what to do once the answer is on its way. If no program asks for it, that is a
    /// person in Doorman's own app.
    async fn change(
        self: &Arc<Self>,
        request: &Request,
        user: u32,
        by: Option<&str>,
        has_left: &Arc<AtomicBool>,
    ) -> Result<(String, Afterwards), NotChanged> {
        let step = request.step().map_err(NotChanged::Problem)?;
        match &step.command {
            Command::Start => return Ok((String::new(), Afterwards::GoOn)), // it runs
            // It only goes back to what someone has approved.
            Command::Undo(which) => {
                return self.undo(which).map(|text| (text, Afterwards::GoOn)).map_err(NotChanged::Problem);
            }
            _ => {}
        }
        if let Some(by) = by
            && self.restrict(step.clone(), by).is_ok()
        {
            let text = step.notes() + "Done without asking. “doorman undo” takes it back.\n";
            return Ok((text, Afterwards::GoOn));
        }
        let log = self.log.lock().unwrap().size();
        let question =
            self.with_changes(request, |changes| Question::new(&step, changes, Some(&log), by.unwrap_or_default()));
        let question = question.map_err(NotChanged::Problem)?;
        let wait = self.one_approval_at_a_time.try_lock();
        let _turn =
            wait.map_err(|_| NotChanged::Problem("Doorman waits for another approval. Answer that first.".into()))?;
        if by.is_some() && self.last_no.lock().unwrap().is_some_and(|last| last.elapsed() < REST_AFTER_NO) {
            return Err(NotChanged::Problem("Someone has just said no. Ask them what they want instead.".into()));
        }
        let has_left = has_left.clone();
        let answer = self.approve(Some(user), &question, move || has_left.load(Ordering::Relaxed)).await;
        if by.is_some() && matches!(answer, Err(NotChanged::Cancelled)) {
            *self.last_no.lock().unwrap() = Some(Instant::now());
        }
        answer?;
        match step.command {
            Command::Quit => return Ok((String::new(), Afterwards::Quit)),
            Command::Uninstall { everything } => {
                return Ok((uninstalled_text(everything).to_string(), Afterwards::Uninstall { everything }));
            }
            _ => {}
        }
        let text = self.with_changes(request, |changes| changes.make(step));
        let text = text.map_err(|error| NotChanged::Problem(error.to_string()));
        self.follow_switch();
        self.rule_changes.send_replace(());
        Ok((text?, Afterwards::GoOn))
    }

    async fn approve(
        self: &Arc<Self>,
        user: Option<u32>,
        question: &Question,
        is_over: impl Fn() -> bool + Send + 'static,
    ) -> Result<(), NotChanged> {
        let (firewall, asked) = (self.clone(), question.clone());
        let answer = spawn_blocking(move || firewall.system.approve(user, &asked, &is_over)).await;
        let answer = answer.unwrap_or_else(|error| Err(NotChanged::Problem(error.to_string())));
        match &answer {
            Ok(()) => self.system.log(&format!("someone has approved to {}", question.text)),
            Err(problem) => self.system.log(&format!("nobody has approved to {}: {problem}", question.text)),
        }
        answer
    }

    fn with_changes<T>(&self, request: &Request, act: impl FnOnce(&Changes) -> T) -> T {
        let router = || {
            let routers = self.system.routers();
            routers.first().copied().ok_or_else(|| io::Error::other(format!("this {PC} isn't on a network")))
        };
        let file = |file: &Path| Ok(request.file(file));
        let (rules, now, settings) = (self.file.path(), self.system.now(), request.settings);
        act(&Changes { rules, now, router: &router, file: &file, settings })
    }

    /// Takes note of whether a profile is in use.
    fn follow_switch(&self) {
        let is_on = !self.profiles.is_off();
        if self.switch.send_if_modified(|last| mem::replace(last, is_on) != is_on) {
            self.system.log(if is_on { "on" } else { "off" });
            self.rule_changes.send_replace(());
            let _ = self.news.send(News::Switched(is_on)); // it's fine if nobody listens
        }
    }

    /// What every program can change without an approval, so that an AI can: restrict the apps that someone has chosen for
    /// this.
    fn restrict(&self, step: Step, by: &str) -> Result<(), String> {
        let made = self.ai_changes.lock().unwrap().make(step, by, self.system.now())?;
        self.rule_changes.send_replace(());
        if let Some(first) = made.first() {
            self.system.log(&format!("{} without an approval, by {by}", first.line));
            let _ = self.news.send(News::ByAi(ByAi { count: made.len(), first: first.clone() }));
        }
        Ok(())
    }

    fn undo(&self, which: &Undo) -> Result<String, String> {
        let count = self.ai_changes.lock().unwrap().undo(which).map_err(|error| error.to_string())?;
        self.rule_changes.send_replace(());
        if count > 0 { Ok("Taken back\n".to_string()) } else { Err("There is nothing to take back.".to_string()) }
    }

    /// Goes on until the client leaves.
    /// Something keeps the connections of apps from Doorman, or no longer does. People get to know it at once.
    pub fn note_protection(&self, protection: Protection) {
        let before = mem::replace(&mut *self.protection.lock().unwrap(), protection.clone());
        if before != protection {
            let _ = self.news.send(News::Protection(protection)); // it's fine if nobody listens
        }
    }

    fn protection(&self) -> Protection {
        self.protection.lock().unwrap().clone()
    }

    async fn tell_news(&self, mut client: BufReader<LocalClient>) -> io::Result<()> {
        let mut news = self.news.subscribe();
        let (state, protection) = (News::Switched(self.is_on()), self.protection());
        client.write_all(format!("{state}\n").as_bytes()).await?;
        if protection != Protection::Everything {
            client.write_all(format!("{}\n", News::Protection(protection)).as_bytes()).await?;
        }
        loop {
            let first = tokio::select! {
                first = news.recv() => first.map_err(io::Error::other)?,
                _ = client.read_u8() => return Ok(()),
            };
            sleep(GATHERING_TIME).await;
            let others = std::iter::from_fn(|| news.try_recv().ok());
            let mut blocked = Vec::new();
            for news in std::iter::once(first).chain(others) {
                match news {
                    News::Blocked(BlockedApps(apps)) => blocked.extend(apps),
                    _ => client.write_all(format!("{news}\n").as_bytes()).await?,
                }
            }
            if !blocked.is_empty() {
                client.write_all(format!("{}\n", BlockedApps(blocked)).as_bytes()).await?;
            }
        }
    }

    async fn answer_request(&self, request: &str, mut client: BufReader<LocalClient>) -> io::Result<()> {
        let today = self.system.now().day;
        let (request, arguments) = request.trim_end().split_once(' ').unwrap_or((request.trim_end(), ""));
        let with_day = |day: Day, text: &str| text.lines().map(|line| format!("{day} {line}\n")).collect::<String>();
        let (files, rest) = match request {
            "log" => {
                self.save_log(false);
                let days = arguments.parse().unwrap_or(Days::Last(1)).range(today);
                let log = self.log.lock().unwrap();
                (log.files(&days), if days.contains(&today) { log.open_connections() } else { String::new() })
            }
            "data" => {
                let meter = self.meter.lock().unwrap();
                (meter.earlier_files(arguments.parse().unwrap_or(1)), with_day(today, &meter.today()))
            }
            "blocklists" => {
                let lists = self.blocklists.status();
                (Vec::new(), lists.iter().map(|list| format!("{list}\n")).collect())
            }
            "update-blocklists" => {
                self.blocklists.ask_again();
                (Vec::new(), String::new())
            }
            // The request says how many lines follow, one for each connection.
            "listed" => {
                let mut connections = (&mut client).take(MAX_REQUEST).lines();
                let mut subjects = String::new();
                for _ in 0..arguments.parse().unwrap_or(0) {
                    let Some(connection) = connections.next_line().await? else { break };
                    subjects += &format!("{}\n", self.subject_of(&connection));
                }
                (Vec::new(), subjects)
            }
            "new-session" => {
                self.session.lock().unwrap().restart(self.system.now());
                self.meter.lock().unwrap().begin_session();
                (Vec::new(), String::new())
            }
            "log-size" => {
                self.save_log(false);
                (Vec::new(), self.log.lock().unwrap().size().to_string())
            }
            "proxies" => (Vec::new(), proxies_text(&self.proxies.list().unwrap_or_default())),
            "routers" => (Vec::new(), self.system.routers().iter().map(|router| format!("{router}\n")).collect()),
            _ => {
                let recent = self.recent.lock().unwrap().list(self.system.now());
                let (data, places) = {
                    let meter = self.meter.lock().unwrap();
                    (meter.list(), meter.places())
                };
                let session = self.session.lock().unwrap().start;
                let limits = self.file.load().map(|rules| self.use_of_limits(&rules)).unwrap_or_default();
                let questions = self.open_questions();
                let problems = self.proxy_problems.lock().unwrap();
                let problems = problems.iter().map(|(name, problem)| format!("the proxy {name}: {problem}")).collect();
                let protection = self.protection();
                let activity = Activity { questions, recent, data, places, session, limits, problems, protection };
                (Vec::new(), activity.to_string())
            }
        };
        for (day, file) in files {
            if request == "log" {
                send_file(file, &mut client).await?;
            } else {
                let text = spawn_blocking(|| fs::read_to_string(file)).await??;
                client.write_all(with_day(day, &text).as_bytes()).await?;
            }
        }
        client.write_all(rest.as_bytes()).await
    }

    /// Rules that would answer the alerts on the screen and those that wait for their turn.
    fn open_questions(&self) -> Vec<Rule> {
        let questions = self.questions.0.lock().unwrap();
        let rule = |(app, Destination { host, .. }): &(AppPath, Destination)| {
            let destination = Destination { host: host.clone(), port: None };
            Rule { action: Action::Allow, app: App::At(app.clone()), destination, until: None }
        };
        questions.keys().map(rule).collect()
    }

    /// What a list's entry is about, if one covers this connection.
    fn subject_of(&self, connection: &str) -> String {
        let listed = connection.parse().ok().and_then(|connection| self.blocklists.find(&connection, None));
        listed.map_or("-".to_string(), |listed| listed.subject.to_string())
    }

    /// Once a second, adds up the apps' data, uses the profile that belongs to the time or the network, watches
    /// its limit, and ends the open connections that have become blocked. Never returns.
    pub async fn watch(self: Arc<Self>) {
        let mut last = None;
        let (mut last_save, mut last_log_limit, mut waits_for_someone) = (Instant::now(), None, false);
        loop {
            self.follow_switch();
            self.follow_network();
            if should_forget(self.file.path()) {
                self.forget_history();
            }
            self.count_data();
            self.log.lock().unwrap().tick(self.system.now());
            self.save_log(false);
            let is_time = last_save.elapsed() >= SAVE_INTERVAL;
            if is_time {
                self.save_data_use();
                last_save = Instant::now();
            }
            let (log_limit, today) = (LogLimit::load(self.file.path()), self.system.now().day);
            let can_tell = waits_for_someone && self.news.receiver_count() > 0;
            if is_time || can_tell || last_log_limit != Some((log_limit, today)) {
                let is_new = last_log_limit.is_some_and(|(last, _)| last != log_limit);
                let result = self.limit_log(&log_limit, is_new);
                waits_for_someone = result.unwrap_or_else(|error| {
                    self.system.log_problem(&format!("can't limit the log of connections: {error}"), "");
                    false
                });
                last_log_limit = Some((log_limit, today));
            }
            self.use_fitting_profile();
            self.follow_streaming_sites();
            let _ = self.ai_changes.lock().unwrap().forget_gone(); // it tries again in a second
            // A mistake in the file changes nothing.
            if let Ok(rules) = self.file.load() {
                let rules = self.without_ended_limits(self.without_ended(rules));
                let rules = if self.is_on() { self.with_pauses(rules) } else { rules };
                let servers = self.ways(&rules).servers;
                let in_force = Some((self.watch_limits(&rules), servers, rules));
                if last != in_force {
                    last = in_force;
                    self.rule_changes.send_replace(());
                }
            }
            sleep(Duration::from_secs(1)).await;
        }
    }

    /// Counts the data of calls and games, and stops those of blocked apps. An app that can't call soon tries again from
    /// other ports, and each of them works until this has seen it. So it looks more often then. Never returns.
    pub async fn watch_flows(self: Arc<Self>) {
        const USUAL_PAUSE: Duration = Duration::from_secs(1);
        const SHORT_PAUSE: Duration = Duration::from_millis(250);
        const ALERT_TIME: Duration = Duration::from_secs(60);
        let (mut last_result, mut last_stop) = (Ok(()), None::<Instant>);
        loop {
            let result = self.count_flows().map_err(|error| format!("can't count calls and games: {error}"));
            if last_result != result {
                if let Err(problem) = &result {
                    self.system.log_problem(problem, ""); // only once, not every second
                }
                last_result = result;
            }
            if self.stop_what_goes_past() {
                last_stop = Some(Instant::now());
            }
            let is_alert = last_stop.is_some_and(|last| last.elapsed() < ALERT_TIME);
            sleep(if is_alert { SHORT_PAUSE } else { USUAL_PAUSE }).await;
        }
    }

    /// People remove an app by dragging it to the Trash. Then this offers to remove the rest too, because the firewall
    /// would go on, and nothing would show it. It asks only once, so that no program can move the app back and forth
    /// until someone gives in.
    pub async fn follow_app(self: Arc<Self>) {
        const LOOKS: usize = 3; // while Finder replaces an app, it's gone for a moment
        let mut looks: usize = 0;
        while looks < LOOKS {
            sleep(Duration::from_secs(1)).await;
            looks = if self.system.is_app_gone() { looks + 1 } else { 0 };
        }
        let _turn = self.one_approval_at_a_time.lock().await;
        if self.approve(None, &Question::about_missing_app(), || false).await.is_ok()
            && let Err(error) = self.system.uninstall(false)
        {
            self.system.log_problem(&format!("can't uninstall: {error}"), "");
        }
    }

    /// Loads the blocklists, and asks for new versions once a week. Never returns.
    pub async fn keep_blocklists(self: Arc<Self>) {
        loop {
            let firewall = self.clone();
            // A long list takes a moment.
            let _ = spawn_blocking(move || firewall.look_after_blocklists()).await;
            sleep(Duration::from_secs(1)).await;
        }
    }

    fn look_after_blocklists(&self) {
        // A mistake in the file changes nothing.
        if self.lists_in_use.list().is_ok_and(|chosen| self.blocklists.choose(&chosen)) {
            self.rule_changes.send_replace(());
        }
        // New versions cost data. While Doorman is off, it only gets those that someone asks for.
        let now = self.is_on().then(|| self.system.now());
        for (address, known) in self.blocklists.due(now) {
            let answer = self.system.download(&address, known.as_deref());
            if let Err(error) = self.blocklists.update(&address, answer, self.system.now()) {
                // The number that curl gives says why. Its words name the host, which can be someone's own.
                let error = error.to_string();
                let reason = error.split_inclusive(')').next().unwrap_or_default();
                self.system.log_problem(&format!("can't update a blocklist: {reason}"), &format!("{address}: {error}"));
            }
            self.rule_changes.send_replace(());
        }
    }

    /// A mistake in their file changes nothing.
    fn follow_streaming_sites(&self) {
        let Ok(hosts) = self.streaming_sites.hosts() else { return };
        if *self.streaming_hosts.lock().unwrap() != hosts {
            *self.streaming_hosts.lock().unwrap() = hosts;
            self.rule_changes.send_replace(());
        }
    }

    /// Another network begins another session.
    fn follow_network(&self) {
        if self.session.lock().unwrap().follow(self.system.way_out(), self.system.now()) {
            self.meter.lock().unwrap().begin_session();
        }
    }

    /// UDP doesn't pass through Doorman, so it looks up what pf has counted.
    fn count_flows(&self) -> io::Result<()> {
        let flows = self.system.flows()?;
        let rules = self.rules_in_force().clone();
        let ways = self.ways(&rules);
        let count = |app: &AppPath, bytes| {
            if ways.has(app) {
                return; // it has counted for the apps already
            }
            let counter = self.meter.lock().unwrap().counter(app.bundle(), None);
            counter.fetch_add(bytes, Ordering::Relaxed);
        };
        let mut open = self.open_flows.lock().unwrap();
        open.follow(flows, |flow| self.system.app_of(flow), count);
        self.call_servers.lock().unwrap().note(open.of_apps());
        Ok(())
    }

    fn ways<'a>(&self, rules: &'a Rules) -> Ways<'a> {
        let is_used = |name: &ProxyName| rules.proxy_rules().any(|rule| rule.proxy.as_ref() == Some(name));
        let has_proxies = rules.proxy_rules().next().is_some();
        let proxies = if has_proxies { self.proxies.list().unwrap_or_default() } else { Vec::new() };
        let known = self.proxy_addresses.lock().unwrap();
        let addresses = |(name, proxy): (ProxyName, Proxy)| {
            let known = || known.get(&name).cloned().unwrap_or_default();
            let addresses = proxy.address().map_or_else(known, |address| vec![address]);
            (proxy, addresses)
        };
        let proxies: Vec<_> = proxies.into_iter().filter(|(name, _)| is_used(name)).map(addresses).collect();
        let is_here = |address: &&SocketAddr| address.ip().is_loopback() || self.system.is_own_address(address.ip());
        let here = proxies.iter().flat_map(|(_, addresses)| addresses).filter(is_here);
        let servers = here.filter_map(|address| self.system.server_at(*address)).collect();
        Ways { rules, proxies, servers }
    }

    /// The local network needs no proxy. Nor does what leads to a proxy, or what the program of a proxy on this Mac opens:
    /// it would go in circles. The processes are the app's, and those that led to it.
    fn way(&self, ways: &Ways, connection: &Connection, processes: &[i32]) -> Way {
        if connection.is_local() || !self.is_on() || ways.lead_to_proxy(connection) {
            return Way::default();
        }
        let is_of_proxy = ways.servers.iter().any(|server| processes.contains(&server.process));
        if is_of_proxy || ways.has(&connection.app) {
            return Way { is_of_proxy, ..Way::default() };
        }
        let has_countries = ways.rules.proxy_rules().any(|rule| matches!(rule.place, ProxyPlace::In(_)));
        let country = has_countries.then(|| self.system.country(connection.address.ip())).flatten();
        let proxy = ways.rules.proxy_rule_for(connection, country).and_then(|rule| rule.proxy.clone());
        let depends_on_site =
            connection.host.is_none() && ways.rules.proxy_rules().any(|rule| rule.could_cover(connection));
        Way { proxy, is_of_proxy, depends_on_site }
    }

    /// Where the data of a connection adds up for its app. Nowhere if it costs no mobile data, or has counted already.
    fn counter_for(&self, connection: &Connection, way: &Way) -> Arc<AtomicU64> {
        if connection.is_local() || way.is_of_proxy {
            return Arc::default();
        }
        let host = Destination::of(connection).host;
        self.meter.lock().unwrap().counter(connection.app.bundle(), Some(host))
    }

    /// Whatever is wrong with the proxy, this never connects directly.
    async fn reach_through(
        self: &Arc<Self>,
        name: &ProxyName,
        app: &AppPath,
        target: &Target,
    ) -> io::Result<ServerStream> {
        let result = async {
            let proxy = self.proxies.find(name)?.ok_or_else(|| io::Error::other("it isn't there any more"))?;
            self.connect_through(name, &proxy, target).await
        };
        let result = result.await;
        match &result {
            Err(error) if error.kind() == ErrorKind::HostUnreachable => {
                self.system.log(&format!("{} can't use the proxy {name}: {error}", app.name()));
            }
            // The details name the app, the proxy and its address.
            Err(error) => {
                self.system.log_problem("an app can't use its proxy", &format!("{}, {name}: {error}", app.name()))
            }
            Ok(_) => {}
        }
        let mut problems = self.proxy_problems.lock().unwrap();
        match &result {
            Err(error) if error.kind() != ErrorKind::HostUnreachable => {
                problems.insert(name.clone(), error.to_string());
            }
            _ => drop(problems.remove(name)),
        }
        result
    }

    async fn connect_through(
        self: &Arc<Self>,
        name: &ProxyName,
        proxy: &Proxy,
        target: &Target,
    ) -> io::Result<ServerStream> {
        let look_up = async |host: Hostname| {
            let firewall = self.clone();
            let addresses = spawn_blocking(move || firewall.system.addresses(&host)).await??;
            let places = addresses.iter().map(|address| SocketAddr::new(*address, proxy.port)).collect();
            self.proxy_addresses.lock().unwrap().insert(name.clone(), places);
            Ok(addresses)
        };
        let plain = |address| {
            let firewall = self.clone();
            async move { firewall.system.connect(None, address).await }
        };
        let with_tls = |address, name| {
            let firewall = self.clone();
            async move { firewall.system.connect_tls(address, name).await }
        };
        proxy.connect(target, look_up, plain, with_tls).await
    }

    /// Loads a small page of Apple's through a proxy, as macOS does to find out whether a network works.
    async fn test_proxy(self: &Arc<Self>, name: &str) -> io::Result<ProxyTest> {
        const HOST: &str = "captive.apple.com";
        let unknown = || io::Error::other(format!("there is no proxy {name}"));
        let name: ProxyName = name.parse().map_err(|_| unknown())?;
        let proxy = self.proxies.find(&name)?.ok_or_else(unknown)?;
        let start = Instant::now();
        let target = |port| Target::Host(HOST.parse().expect("a host's name"), port);
        let request = format!("GET /hotspot-detect.html HTTP/1.0\r\nHost: {HOST}\r\n\r\n");
        let mut page = Vec::new();
        let load = async {
            match self.connect_through(&name, &proxy, &target(80)).await? {
                ServerStream::Tcp(mut stream) => {
                    stream.write_all(request.as_bytes()).await?;
                    stream.take(MAX_REQUEST).read_to_end(&mut page).await
                }
                ServerStream::Pipe(mut stream) => {
                    stream.write_all(request.as_bytes()).await?;
                    stream.take(MAX_REQUEST).read_to_end(&mut page).await
                }
            }
        };
        let loaded = timeout(PATIENCE, load).await;
        match loaded.map_err(|_| io::Error::other(format!("{HOST} doesn’t answer through it")))? {
            Err(error) if error.kind() == ErrorKind::HostUnreachable => {
                self.connect_through(&name, &proxy, &target(443)).await?;
                Ok(ProxyTest { time: start.elapsed(), is_only_for_https: true })
            }
            Ok(_) if page.is_empty() => Err(proxy.explain_end()),
            Ok(_) if !String::from_utf8_lossy(&page).contains("Success") => {
                Err(io::Error::other(format!("it changes the page of {HOST}")))
            }
            result => result.map(|_| ProxyTest { time: start.elapsed(), is_only_for_https: false }),
        }
    }

    /// What doesn't pass through Doorman stops too if its app is blocked: calls, games and older connections. pf forgets a
    /// flow that it blocks, but the app can go on trying. So its port stays blocked for as long as the app has it. Returns
    /// whether something more had to stop.
    fn stop_what_goes_past(&self) -> bool {
        let open: Vec<(AppPath, Flow)> = {
            let open = self.open_flows.lock().unwrap();
            open.of_apps().map(|(app, flow)| (app.clone(), flow.clone())).collect()
        };
        let last = self.stopped.borrow().clone();
        let older = if self.is_on() { self.system.older_connections() } else { Ok(Vec::new()) };
        let older = older.unwrap_or_else(|_| last.connections.iter().cloned().collect()); // rather than let them go on
        if open.is_empty() && older.is_empty() && last == Stopped::default() {
            return false;
        }
        let rules = self.rules_in_force().clone();
        let ways = self.ways(&rules);
        let block = |app: &AppPath, address: SocketAddr, is_call: bool| {
            self.block_unseen(&rules, &ways, Connection { app: app.clone(), host: None, address, is_call })
        };
        let mut stopped = Stopped { flows: last.flows, connections: HashSet::new() };
        for (app, flows) in &mut stopped.flows {
            let ports = self.system.udp_ports(app).ok();
            let has_port = |port: u16| ports.as_ref().is_none_or(|ports| ports.contains(&port)); // rather than let it go on
            flows.retain(|flow| has_port(flow.local.port()) && block(app, flow.remote, true).is_some());
        }
        stopped.flows.retain(|_, flows| !flows.is_empty());
        let mut has_more = false;
        for (app, flow) in open {
            let is_known = stopped.flows.values().flatten().any(|other| other.shares_way_with(&flow));
            if !is_known && let Some((connection, list)) = block(&app, flow.remote, true) {
                self.note_stopped(&connection, list);
                stopped.flows.entry(app).or_default().push(flow);
                has_more = true;
            }
        }
        for older in older {
            let is_call = self.call_servers.lock().unwrap().have(&older.app, older.remote, &[]);
            let Some((connection, list)) = block(&older.app, older.remote, is_call) else { continue };
            if !last.connections.contains(&older) {
                self.note_stopped(&connection, list);
                has_more = true;
            }
            stopped.connections.insert(older);
        }
        self.stopped.send_if_modified(|last| mem::replace(last, stopped) != *last);
        has_more
    }

    /// What Doorman says about a connection that it can't look into, such as a call. If it blocks it, this returns the
    /// connection and the blocklist that wants that.
    fn block_unseen(&self, rules: &Rules, ways: &Ways, connection: Connection) -> Option<(Connection, Option<String>)> {
        if self.way(ways, &connection, &[]).proxy.is_some() {
            return Some((connection, None)); // it would go around it
        }
        let Decision { action, list } = self.decide_by(rules, &connection, None)?;
        // An allow list often lacks the parts of macOS that keep the Mac in its own network.
        let is_spared = connection.is_local()
            && connection.app.is_part_of_system()
            && self.is_only_missing_on_the_list(&connection);
        (action == Action::Block && !is_spared).then_some((connection, list))
    }

    /// Whether an app may begin this call or game, for a system where its first packet comes here. Notes it if not.
    pub fn allows_call(&self, app: &AppPath, flow: &Flow) -> bool {
        if !self.is_on() || flow.is_search() {
            return true;
        }
        let rules = self.rules_in_force().clone();
        let connection = Connection { app: app.clone(), host: None, address: flow.remote, is_call: true };
        let blocked = self.block_unseen(&rules, &self.ways(&rules), connection);
        if let Some((connection, list)) = &blocked {
            self.note_stopped(connection, list.clone());
        }
        blocked.is_none()
    }

    fn note_stopped(&self, connection: &Connection, list: Option<String>) {
        self.report(Action::Block, connection, "");
        if list.is_none() {
            self.tell_about(connection);
        }
        self.log.lock().unwrap().add(&LoggedConnection {
            start: self.system.now(),
            seconds: 0,
            is_open: false,
            action: Action::Block,
            program: connection.app.clone(),
            started_by: String::new(),
            signer: None,
            host: None,
            address: connection.address,
            is_call: connection.is_call,
            path: None,
            proxy: None,
            sent: 0,
            received: 0,
            list,
            speed: 0,
            download_seconds: Some(0),
            max_speed: 0,
        });
    }

    /// What apps have done, and which sites someone has visited.
    fn forget_history(&self) {
        let now = self.system.now();
        *self.recent.lock().unwrap() = Recent::default();
        self.session.lock().unwrap().restart(now);
        let log = self.log.lock().unwrap().forget(now);
        let data = self.meter.lock().unwrap().forget();
        if let Err(error) = log.and(data).and(self.icons.forget()) {
            self.system.log_problem(&format!("can't delete all of the history: {error}"), "");
        }
    }

    fn count_data(&self) {
        let counted = self.profiles.current().and_then(|profile| {
            let mut meter = self.meter.lock().unwrap();
            // A mistake in the file changes nothing.
            if let Ok(rules) = self.file.load() {
                meter.follow_limits(&profile, &rules);
            }
            meter.tick(self.system.now().day, &profile)
        });
        if let Err(error) = counted {
            self.system.log_problem(&format!("can't save the data use: {error}"), "");
        }
    }

    fn use_fitting_profile(&self) {
        // A mistake in a profile's file shows when someone opens the window.
        let switch = self.automatic.lock().unwrap().check(self.system.now(), &self.system.routers());
        let Ok(Some(switch)) = switch else { return };
        self.follow_switch();
        if let Choice::Profile(name) = &switch.to {
            self.system.log(&format!("uses the profile {name} from now on"));
        }
        if switch.reason != Reason::Network {
            let _ = self.news.send(News::Scheduled(switch)); // it's fine if nobody listens
        }
    }

    /// Removes the rules that have ended, from the file too.
    fn without_ended(&self, mut rules: Rules) -> Rules {
        if rules.remove_where(|rule| self.has_ended(rule))
            && let Err(error) = self.file.change(|rules| rules.remove_where(|rule| self.has_ended(rule)))
        {
            self.system.log_problem(&format!("can't remove a rule that has ended: {error}"), "");
        }
        rules
    }

    /// Removes the limits whose time is over, from the file too.
    fn without_ended_limits(&self, mut rules: Rules) -> Rules {
        for usage in self.use_of_limits(&rules) {
            let LimitUse { part, limit, .. } = &usage;
            if !limit.has_ended(self.system.now()) {
                continue;
            }
            rules.set_limit(part, None);
            let removed = self.file.change(|rules| {
                if rules.limits().any(|other| other == (part, limit)) {
                    rules.set_limit(part, None); // rather than another one that someone has just set
                }
            });
            match removed {
                Ok(()) => drop(self.news.send(News::LimitEnded(LimitEnded(usage)))),
                Err(error) => self.system.log_problem(&format!("can't remove a limit that has ended: {error}"), ""),
            }
        }
        rules
    }

    /// Blocks for a while what downloads too fast, in the file too.
    fn with_pauses(&self, mut rules: Rules) -> Rules {
        let too_fast = self.log.lock().unwrap().too_fast(&rules, self.system.now());
        for (rule, pause) in too_fast {
            self.system.log(&format!("{rule}, because it downloads too fast"));
            if let Err(error) = self.file.change(|rules| rules.add(rule.clone())) {
                self.system.log_problem(&format!("can't save that: {error}"), "");
            }
            if let Err(error) = self.ai_changes.lock().unwrap().add_result_of(&pause, &rule) {
                self.system.log_problem(&format!("can't save what an AI has caused: {error}"), "");
            }
            self.log.lock().unwrap().forget_speed(&rule);
            let _ = self.news.send(News::Paused(Paused(rule.clone()))); // it's fine if nobody listens
            rules.add(rule);
        }
        rules
    }

    fn has_ended(&self, rule: &Rule) -> bool {
        match (rule.until, &rule.app) {
            (Some(End::At(end)), _) => end <= self.system.now(),
            (Some(End::Quit), App::At(app)) => !self.system.is_running(app),
            _ => false,
        }
    }

    /// Tells the person at the Mac when a limit comes near, and when it is reached. Returns those that are.
    fn watch_limits(&self, rules: &Rules) -> Vec<Part> {
        let limits = self.use_of_limits(rules);
        let stages = limits.iter().map(|usage| (usage.part.clone(), usage.stage())).collect();
        let last = mem::replace(&mut *self.limit_stages.lock().unwrap(), stages);
        for usage in &limits {
            let stage = usage.stage();
            if stage > last.get(&usage.part).copied().unwrap_or_default()
                && let Ok(profile) = self.profiles.current()
                && let Some((title, text)) = usage.notice(&profile, self.system.now())
            {
                let (stages, part) = (self.limit_stages.clone(), usage.part.clone());
                let is_over = move || stages.lock().unwrap().get(&part) != Some(&stage);
                self.system.tell(&title, &text, Box::new(is_over));
            }
        }
        limits.into_iter().filter(|usage| usage.stage() == Stage::Reached).map(|usage| usage.part).collect()
    }

    fn use_of_limits(&self, rules: &Rules) -> Vec<LimitUse> {
        let Ok(profile) = self.profiles.current() else { return Vec::new() };
        let meter = self.meter.lock().unwrap();
        let use_of = |(part, limit): (&Part, &Limit)| {
            let used = meter.used_by(&profile, part, limit);
            LimitUse { part: part.clone(), used, limit: *limit }
        };
        rules.limits().map(use_of).collect()
    }

    /// Whether a limit that covers this connection is reached. The local network has none.
    fn is_over_limit(&self, connection: &Connection) -> bool {
        let host = Destination::of(connection).host;
        let covers =
            |(part, stage): (&Part, &Stage)| *stage == Stage::Reached && part.covers(&connection.app, Some(&host));
        !connection.is_local() && self.limit_stages.lock().unwrap().iter().any(covers)
    }

    /// Writes down what isn't in a file yet, before the firewall stops.
    pub fn save(&self) {
        self.save_data_use();
        self.save_log(true);
    }

    fn save_data_use(&self) {
        if let Err(error) = self.meter.lock().unwrap().save() {
            self.system.log_problem(&format!("can't save the data use: {error}"), "");
        }
    }

    fn save_log(&self, with_open_connections: bool) {
        let mut log = self.log.lock().unwrap();
        if let Err(error) = if with_open_connections { log.save_all() } else { log.save() } {
            self.system.log_problem(&format!("can't save the log of connections: {error}"), "");
        }
    }

    /// Deletes what the log shouldn't keep any more. The first time, people get to know that before. Returns whether nobody
    /// was there to tell it to.
    fn limit_log(&self, limit: &LogLimit, is_new: bool) -> io::Result<bool> {
        let (now, size) = (self.system.now(), self.log.lock().unwrap().size());
        if is_new {
            self.log_notices.begin(limit, now.day, limit.surplus(&size, now) > 0)?;
        }
        let notice = limit.notice(&size, now.day, || self.system.free_space());
        let waits = notice.is_some() && !self.log_notices.allow(limit, now.day);
        let waits_for_someone = match notice {
            Some(notice) => {
                let tell = |notice| self.news.send(News::Log(notice)).is_ok();
                self.log_notices.tell(notice, limit, now.day, tell)?
            }
            None => false,
        };
        let limit = if waits { limit.without_time() } else { *limit };
        self.log.lock().unwrap().limit(&limit, now)?;
        self.meter.lock().unwrap().forget_old(&limit, now)?;
        self.icons.forget_old(&limit)?;
        Ok(waits_for_someone)
    }

    /// Decides about a connection that an app has opened, and passes its data on until it ends. The function finds out who
    /// that is. None if the app has closed the connection already, or has quit.
    pub async fn handle(
        self: Arc<Self>,
        mut app: TcpStream,
        app_end: SocketAddr,
        origin: impl FnOnce() -> io::Result<Option<Origin>> + Send + 'static,
    ) {
        if self.serve(&mut app, app_end, origin).await.is_err() {
            // Tells the app that the connection failed. A normal close would look like the end of the data.
            let _ = app.set_zero_linger();
        }
    }

    async fn serve(
        self: &Arc<Self>,
        app: &mut TcpStream,
        app_end: SocketAddr,
        origin: impl FnOnce() -> io::Result<Option<Origin>> + Send + 'static,
    ) -> io::Result<()> {
        app.set_nodelay(true)?; // macOS refuses that once both sides have finished
        let origin = spawn_blocking(origin).await?.inspect_err(|error| {
            let (reason, found) = without_details(error);
            self.system.log_problem(
                &format!("can't tell which app has connected: {reason}"),
                &format!("at {app_end}, {found}"),
            );
        })?;
        let Some(origin) = origin else {
            self.system.log("an app has closed its connection already");
            return Ok(());
        };
        let (sender, signer) = watch::channel(None);
        let (firewall, asked) = (self.clone(), origin.clone());
        spawn_blocking(move || sender.send(Some(firewall.system.signer(&asked)))); // it finds out while the app sends
        let (first_bytes, host) = read_first_bytes(app).await?;
        let mut next = Some(Beginning { first_bytes, host, server: None });
        while let Some(beginning) = next {
            next = self.admit(app, app_end.ip(), &origin, signer.clone(), beginning).await?;
        }
        Ok(())
    }

    /// Decides about a connection, and passes its data on until it ends. Browsers open connections before they need them, and
    /// some name the host only when they do. Then this returns how the connection really begins: that can lead to another
    /// decision, and nothing has been passed on yet.
    async fn admit(
        self: &Arc<Self>,
        app: &mut TcpStream,
        from: IpAddr,
        origin: &Origin,
        mut signer: watch::Receiver<Option<Signer>>,
        Beginning { mut first_bytes, host, server }: Beginning,
    ) -> io::Result<Option<Beginning>> {
        let Origin { app: program, address, .. } = origin;
        let is_call = |first_bytes: &[u8]| self.call_servers.lock().unwrap().have(program, *address, first_bytes);
        let connection = Connection { app: program.clone(), host, address: *address, is_call: is_call(&first_bytes) };
        let way = || {
            let rules = self.rules_in_force();
            self.way(&self.ways(&rules), &connection, &origin.processes)
        };
        // The site must not see this Mac if it needs a proxy.
        if first_bytes.is_empty() && WEB_PORTS.contains(&address.port()) && way().depends_on_site {
            if !speaks(app).await? {
                return Ok(None);
            }
            let (first_bytes, host) = read_first_bytes(app).await?;
            return Ok(Some(Beginning { first_bytes, host, server: None }));
        }
        let rule_changes = self.rule_changes.subscribe(); // before the decision, so none goes unnoticed
        let decision = self.decide(&connection, http_request(&first_bytes).as_deref());
        let depends_on_signer = decision
            .as_ref()
            .is_none_or(|decision| decision.action == Action::Allow && self.app_with_rule(&connection).is_some());
        let patience = if depends_on_signer { Duration::MAX } else { SIGNER_PATIENCE };
        let found = timeout(patience, signer.wait_for(Option::is_some)).await;
        let signer = found.ok().and_then(Result::ok).and_then(|signer| signer.clone());
        let decision = match decision {
            Some(Decision { action: Action::Allow, .. }) if !self.is_genuine(&connection, signer.as_ref()).await => {
                Decision::from(Action::Block)
            }
            Some(decision) => decision,
            None => Decision::from(self.ask(&connection, origin, signer.as_ref()).await),
        };
        let Decision { action, list } = decision;
        self.report(action, &connection, &origin.started_by);
        let way = way();
        let logged = LoggedConnection {
            start: self.system.now(),
            seconds: 0,
            is_open: false,
            action,
            program: connection.app.clone(),
            started_by: origin.started_by.clone(),
            signer,
            host: connection.host.clone(),
            address: connection.address,
            is_call: connection.is_call,
            path: http_path(&first_bytes),
            sent: 0,
            received: 0,
            list,
            speed: 0,
            download_seconds: Some(0),
            proxy: way.proxy.clone().filter(|_| action == Action::Allow),
            max_speed: 0,
        };
        self.warn_about(&logged);
        if action == Action::Block {
            self.log.lock().unwrap().add(&logged);
            if logged.list.is_none() {
                self.tell_about(&connection);
            }
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let block = |path: Option<String>, list: Option<String>| {
            self.report(Action::Block, &connection, &logged.started_by);
            let blocked =
                LoggedConnection { start: self.system.now(), action: Action::Block, path, list, ..logged.clone() };
            self.warn_about(&blocked);
            self.log.lock().unwrap().add(&blocked);
        };
        // An app can ask for several web addresses on one connection. Only plain HTTP shows them.
        let may_send = |bytes: &[u8]| {
            let Some(request) = http_request(bytes) else { return true };
            match self.decide(&connection, Some(&request)) {
                Some(Decision { action: Action::Block, list }) => {
                    block(http_path(bytes), list);
                    false
                }
                _ => true,
            }
        };
        let traffic = self.log.lock().unwrap().open(LoggedConnection { is_open: true, ..logged.clone() });
        let total = Mutex::new(self.counter_for(&connection, &way));
        let count = Count { total: &total, sent: &traffic.sent, received: &traffic.received };
        let pace = Pace::default();
        pace.set(self.throttles_for(&connection));
        let result = tokio::select! {
            result = async {
                let mut server = match server {
                    Some((proxy, server)) if proxy == way.proxy => server,
                    _ => match &way.proxy {
                        Some(name) => {
                            self.reach_through(name, &connection.app, &Target::of(&connection, &first_bytes)).await?
                        }
                        None => ServerStream::Tcp(self.reach(&connection, from, &traffic).await?),
                    },
                };
                if first_bytes.is_empty() && app_speaks_first(app, &mut server).await? {
                    let host;
                    (first_bytes, host) = read_first_bytes(app).await?;
                    if host.is_some() || is_call(&first_bytes) != connection.is_call {
                        let server = Some((way.proxy.clone(), server));
                        return Ok(Some(Beginning { first_bytes, host, server }));
                    }
                }
                relay(app, server, &first_bytes, count, &pace, may_send).await?;
                Ok(None)
            } => result,
            end = self.follow_rules(&connection, &origin.processes, &way.proxy, rule_changes, &pace, &total) => {
                if let Ended::Blocked(list) = end {
                    block(logged.path.clone(), list);
                }
                Err(io::ErrorKind::PermissionDenied.into())
            }
        };
        let mut log = self.log.lock().unwrap();
        if matches!(result, Ok(Some(_))) {
            log.withdraw(&traffic)
        } else {
            log.end(&traffic)
        }
        result
    }

    /// Connects an app to its server, from the app's own address. The log gets the address that answers.
    async fn reach(
        self: &Arc<Self>,
        connection: &Connection,
        from: IpAddr,
        traffic: &Arc<Traffic>,
    ) -> io::Result<TcpStream> {
        let (firewall, wanted) = (self.clone(), connection.clone());
        let others =
            async { spawn_blocking(move || firewall.other_addresses(&wanted, from)).await.unwrap_or_default() };
        let attempt = |to| {
            let firewall = self.clone();
            async move { firewall.system.connect(source(from, to), to).await }
        };
        let server = connect(connection.address, others, attempt).await?;
        let address = server.peer_addr()?;
        if address != connection.address {
            let (destination, wanted) = (Destination::of(connection), connection.address.ip());
            self.system.log(&format!("{destination} answers at {}, not at {wanted}", address.ip()));
            self.log.lock().unwrap().move_to(address, traffic);
        }
        Ok(server)
    }

    /// Where else the host is. Only on the same network, because an app may count on its VPN. Nowhere if the app has its
    /// address from elsewhere, such as to test one server.
    fn other_addresses(&self, connection: &Connection, from: IpAddr) -> Vec<SocketAddr> {
        const MOST: usize = 3; // of each kind
        let wanted = connection.address;
        let network_to = |to| self.system.network(source(from, to), to);
        let (Some(host), Some(network)) = (&connection.host, network_to(wanted)) else { return Vec::new() };
        let addresses = self.system.addresses(host).unwrap_or_default();
        if !addresses.contains(&wanted.ip()) {
            return Vec::new();
        }
        let is_allowed = |to: &SocketAddr| {
            let decision = self.decide(&Connection { address: *to, ..connection.clone() }, None);
            decision.is_some_and(|decision| decision.action == Action::Allow)
        };
        let others = addresses.iter().map(|&ip| SocketAddr::new(ip, wanted.port())).filter(|to| *to != wanted);
        let others = others.filter(|to| is_allowed(to) && network_to(*to).as_ref() == Some(&network));
        let (same_kind, other_kind): (Vec<_>, Vec<_>) = others.partition(|to| to.is_ipv4() == wanted.is_ipv4());
        // Often, only IPv4 or only IPv6 works. So the other kind comes first.
        other_kind.into_iter().take(MOST).chain(same_kind.into_iter().take(MOST)).collect()
    }

    /// Tells that an app can't connect, unless someone has decided that. Once a day is enough for each app.
    fn tell_about(&self, connection: &Connection) {
        let app = connection.app.bundle();
        if app.is_part_of_system() || !self.is_only_missing_on_the_list(connection) {
            return;
        }
        if self.told.lock().unwrap().is_new(self.system.now().day, app.to_string()) {
            let _ = self.news.send(News::Blocked(BlockedApps(vec![app]))); // it's fine if nobody listens
        }
    }

    /// Warns about what an app has just done, if that is almost certainly bad.
    fn warn_about(&self, connection: &LoggedConnection) {
        let contact = Contact::of_line(connection, &self.last_good.lock().unwrap());
        let Some(warning) = Warning::about(&contact).filter(Warning::is_urgent) else { return };
        if self.told.lock().unwrap().is_new(self.system.now().day, warning.key()) {
            let _ = self.news.send(News::Warning(warning)); // it's fine if nobody listens
        }
    }

    fn is_only_missing_on_the_list(&self, connection: &Connection) -> bool {
        let is_for_everything =
            |rule: &Rule| rule.app == App::Any && rule.destination == Destination { host: Host::Any, port: None };
        let rule = self.last_good.lock().unwrap().deciding_rule(connection).cloned();
        !self.is_over_limit(connection)
            && rule.is_some_and(|rule| rule.action == Action::Block && is_for_everything(&rule))
    }

    fn report(&self, action: Action, connection: &Connection, started_by: &str) {
        let destination = Destination::of(connection);
        self.system.log(&format!("{action} {} {destination}", connection.app));
        // The menu has one line for the calls of an app, wherever they go.
        let destination = if connection.is_call { Destination::CALLS } else { destination };
        let rule = Rule { action, app: App::At(connection.app.bundle()), destination, until: None };
        self.recent.lock().unwrap().add(rule, self.system.now(), started_by);
    }

    /// Keeps an open connection's speed up to date, and where its data counts: a program can connect first, and become a
    /// proxy then, as `ssh -D` does. Returns once the connection can't go on.
    async fn follow_rules(
        &self,
        connection: &Connection,
        processes: &[i32],
        proxy: &Option<ProxyName>,
        mut rule_changes: watch::Receiver<()>,
        pace: &Pace,
        total: &Mutex<Arc<AtomicU64>>,
    ) -> Ended {
        while rule_changes.changed().await.is_ok() {
            if let Some(Decision { action: Action::Block, list }) = self.decide(connection, None) {
                return Ended::Blocked(list);
            }
            let way = {
                let rules = self.rules_in_force();
                self.way(&self.ways(&rules), connection, processes)
            };
            if way.proxy != *proxy {
                return Ended::OtherWay;
            }
            *total.lock().unwrap() = self.counter_for(connection, &way);
            pace.set(self.throttles_for(connection));
        }
        Ended::Blocked(None)
    }

    /// None if the connection may be as fast as it can. That's always so within the local network.
    fn throttles_for(&self, connection: &Connection) -> Vec<Arc<Throttle>> {
        if connection.is_local() || !self.is_on() {
            return Vec::new();
        }
        let limits = {
            let (rules, streaming) = (self.last_good.lock().unwrap(), self.streaming_hosts.lock().unwrap());
            rules.speed_limits_for(connection, &streaming)
        };
        let mut throttles = self.throttles.lock().unwrap();
        limits.iter().map(|limit| throttles.get(limit)).collect()
    }

    /// None if someone has to be asked. The request is the web address without its host, if that is known.
    fn decide(&self, connection: &Connection, request: Option<&str>) -> Option<Decision> {
        self.decide_by(&self.rules_in_force(), connection, request)
    }

    fn decide_by(&self, rules: &Rules, connection: &Connection, request: Option<&str>) -> Option<Decision> {
        if !self.is_on() {
            return Some(Action::Allow.into());
        }
        if self.is_over_limit(connection) {
            return Some(Action::Block.into());
        }
        let Some(Listed { subject, list }) = self.blocklists.find(connection, request) else {
            return rules.decide(connection).map(Decision::from);
        };
        let action = rules.decide_listed(connection, subject);
        Some(Decision { action, list: (action == Action::Block).then_some(list) })
    }

    /// Reads the rules each time, so an edit applies at once. A mistake in them leaves the last good ones in force.
    fn rules_in_force(&self) -> MutexGuard<'_, Rules> {
        let mut rules = self.last_good.lock().unwrap();
        match self.file.load() {
            Ok(current) => *rules = current,
            Err(error) => {
                let (problem, details) = without_details(&error);
                self.system.log_problem(&problem, &details);
            }
        }
        let now = self.system.now();
        rules.remove_where(|rule| matches!(rule.until, Some(End::At(end)) if end <= now));
        rules
    }

    /// The app that the deciding rule was made for. None if that is about more, such as a whole folder.
    fn app_with_rule(&self, connection: &Connection) -> Option<AppPath> {
        let rule = self.last_good.lock().unwrap().deciding_rule(connection).cloned();
        let Rule { app: App::At(app), .. } = rule.filter(|_| self.is_on())? else { return None };
        (app == connection.app || app == connection.app.bundle()).then_some(app)
    }

    /// Whether the app that a rule is about is still the one that it was made for. Asks if somebody else has signed it
    /// now. It also asks if macOS can't say who, because a program could make that happen.
    async fn is_genuine(self: &Arc<Self>, connection: &Connection, signer: Option<&Signer>) -> bool {
        let Some(app) = self.app_with_rule(connection) else { return true };
        let Some(signer) = signer.filter(|signer| !signer.has_quit()) else { return false };
        let verdict = self.signers.lock().unwrap().judge(&app, signer);
        let action = match verdict {
            Verdict::Genuine => Action::Allow,
            Verdict::Refused => return false,
            Verdict::Different(before) => {
                let question = (app.clone(), signer.clone());
                self.signer_questions.ask(question, self.ask_about_signer(&app, before, signer)).await
            }
        };
        let is_genuine = action == Action::Allow;
        if is_genuine && let Err(error) = self.signers.lock().unwrap().accept(&app, signer) {
            self.system.log_problem(&format!("can't save who has signed an app: {error}"), app.as_str());
        }
        is_genuine
    }

    async fn ask_about_signer(self: &Arc<Self>, app: &AppPath, before: Signer, now: &Signer) -> Action {
        let _turn = self.one_alert_at_a_time.lock().await;
        self.system.log(&format!("{app} was signed by {before}, and now: {now}"));
        let (firewall, about, signer) = (self.clone(), app.clone(), now.clone());
        let ask = move || firewall.system.ask_about_signer(&about, &before, &signer);
        let mut answer = spawn_blocking(ask).await.ok().flatten();
        if answer == Some(Action::Allow) {
            let _turn = self.one_approval_at_a_time.lock().await;
            if self.approve(None, &Question::about_signer(app, now), || false).await.is_err() {
                answer = None;
            }
        }
        let mut signers = self.signers.lock().unwrap();
        match answer {
            Some(Action::Block) => signers.refuse(app, now),
            Some(Action::Allow) if !now.is_conclusive() => signers.excuse(app),
            _ => {}
        }
        answer.unwrap_or(Action::Block)
    }

    async fn ask(self: &Arc<Self>, connection: &Connection, origin: &Origin, signer: Option<&Signer>) -> Action {
        let Some(signer) = signer.filter(|signer| !signer.has_quit()) else { return Action::Block };
        let question = (connection.app.bundle(), Destination::of(connection));
        self.questions.ask(question, self.show_alert(connection, origin, signer)).await
    }

    async fn show_alert(self: &Arc<Self>, connection: &Connection, origin: &Origin, signer: &Signer) -> Action {
        let _turn = self.one_alert_at_a_time.lock().await;
        // The answer to the alert before this one may cover this connection too.
        if let Some(Decision { action, .. }) = self.decide(connection, None) {
            return action;
        }
        let (firewall, about, origin, signer) = (self.clone(), connection.clone(), origin.clone(), signer.clone());
        let ask = move || firewall.system.ask(&about, &origin, &signer, &|| firewall.decide(&about, None).is_some());
        let Some(answer) = spawn_blocking(ask).await.ok().flatten() else {
            return self.decide(connection, None).map_or(Action::Block, |decision| decision.action);
        };
        let now = self.system.now();
        let Some(rule) = answer.rule(&connection.app, &Destination::of(connection).host, now) else {
            return answer.action; // only for this time
        };
        let _turn = self.one_approval_at_a_time.lock().await;
        let question = Question::about_rule(&rule, now);
        if self.approve(None, &question, || false).await.is_err() {
            return Action::Block;
        }
        if let Err(error) = self.file.change(|rules| rules.add(rule)) {
            self.system.log_problem(&format!("can't save the answer: {error}"), "");
        }
        answer.action
    }
}

/// The own address for a server, if an app has this one. An address of IPv4 can't reach one of IPv6.
fn source(from: IpAddr, to: SocketAddr) -> Option<IpAddr> {
    (from.is_ipv4() == to.is_ipv4()).then_some(from)
}

/// In parts, because the connections of a day can be many. The file can be gone since someone has asked for it.
async fn send_file(file: PathBuf, client: &mut BufReader<LocalClient>) -> io::Result<()> {
    const PART: u64 = 1 << 18;
    let Ok(mut file) = fs::File::open(file) else { return Ok(()) };
    loop {
        let read = move || {
            let mut part = Vec::new();
            (&mut file).take(PART).read_to_end(&mut part).map(|_| (part, file))
        };
        let (part, rest) = spawn_blocking(read).await??;
        if part.is_empty() {
            return Ok(());
        }
        client.write_all(&part).await?;
        file = rest;
    }
}

/// Nobody can guess it.
pub(crate) fn random_code() -> String {
    random::<16>().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads what an app says first, until that names the host it wants, or no host. Empty if the app is silent.
async fn read_first_bytes(app: &mut TcpStream) -> io::Result<(Vec<u8>, Option<Hostname>)> {
    let mut bytes = Vec::with_capacity(4096);
    while bytes.len() < FIRST_BYTES_LIMIT {
        let patience = if needs_the_rest(&bytes) { Duration::MAX } else { FIRST_BYTES_TIMEOUT };
        let Ok(length) = timeout(patience, app.read_buf(&mut bytes)).await else { break };
        if length? == 0 {
            break;
        }
        if let Ok(host) = requested_host(&bytes) {
            return Ok((bytes, host));
        }
    }
    Ok((bytes, None))
}

/// Waits until a silent app or its server says something. Says whether it is the app.
async fn app_speaks_first(app: &mut TcpStream, server: &mut ServerStream) -> io::Result<bool> {
    let has_server_spoken = tokio::select! {
        biased;
        is_app = speaks(app) => return is_app,
        is_server = server.speaks() => is_server?,
    };
    if has_server_spoken {
        return Ok(false);
    }
    app.shutdown().await?; // the server has left without a word, but the app may still speak
    speaks(app).await
}

/// Where the bytes of a connection are added up.
struct Count<'a> {
    /// Can change while the connection is open.
    total: &'a Mutex<Arc<AtomicU64>>,
    sent: &'a AtomicU64,
    received: &'a AtomicU64,
}

async fn relay(
    app: &mut TcpStream,
    server: ServerStream,
    first_bytes: &[u8],
    count: Count<'_>,
    pace: &Pace,
    may_send: impl Fn(&[u8]) -> bool,
) -> io::Result<()> {
    match server {
        ServerStream::Tcp(mut server) => {
            server.set_nodelay(true)?;
            let (from, to) = server.split();
            let result = relay_with(app, from, to, first_bytes, count, pace, may_send).await;
            if result.is_err() {
                let _ = server.set_zero_linger();
            }
            result
        }
        ServerStream::Pipe(server) => {
            let (from, to) = split(server);
            relay_with(app, from, to, first_bytes, count, pace, may_send).await
        }
    }
}

async fn relay_with(
    app: &mut TcpStream,
    from_server: impl AsyncRead + Unpin,
    mut to_server: impl AsyncWrite + Unpin,
    first_bytes: &[u8],
    count: Count<'_>,
    pace: &Pace,
    may_send: impl Fn(&[u8]) -> bool,
) -> io::Result<()> {
    let add = |bytes: usize, sum: &AtomicU64| {
        count.total.lock().unwrap().fetch_add(bytes as u64, Ordering::Relaxed);
        sum.fetch_add(bytes as u64, Ordering::Relaxed);
    };
    to_server.write_all(first_bytes).await?;
    add(first_bytes.len(), count.sent);
    let (from_app, to_app) = app.split();
    // `may_send` looks for another request at the start of each portion. On Macs, uploads gain nothing from larger ones.
    let largest = if cfg!(windows) && http_request(first_bytes).is_none() { LARGEST_PORTION } else { PORTION };
    let sending = pass(from_app, to_server, |bytes| add(bytes, count.sent), pace, may_send, largest);
    let count_received = |bytes| add(bytes, count.received);
    let receiving = pass(from_server, to_app, count_received, pace, |_| true, LARGEST_PORTION);
    tokio::try_join!(sending, receiving).map(drop)
}

/// How much Doorman passes on at once. Each time costs the system about the same, so fast transfers get larger portions. On
/// Windows, more than 64 KB make nothing faster, and need memory of the kernel.
const PORTION: usize = 16 * 1024;
const LARGEST_PORTION: usize = if cfg!(windows) { 64 * 1024 } else { 256 * 1024 };

/// Passes data on until its end, no faster than it may be, and tells how many bytes it was each time. The portions grow while
/// there is more, so that quiet connections need little memory.
async fn pass(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    count: impl Fn(usize),
    pace: &Pace,
    may_pass: impl Fn(&[u8]) -> bool,
    largest: usize,
) -> io::Result<()> {
    let mut buffer = vec![0; PORTION];
    loop {
        let portion = pace.portion().min(buffer.len());
        let length = from.read(&mut buffer[..portion]).await?;
        if length == 0 {
            return to.shutdown().await;
        }
        if !may_pass(&buffer[..length]) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        pace.pass(length).await;
        to.write_all(&buffer[..length]).await?;
        count(length);
        if length == buffer.len() && length < largest {
            buffer = vec![0; 2 * length];
        }
    }
}
