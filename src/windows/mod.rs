//! The firewall on Windows. Its network leads new connections here, and says which app has made them.

mod administrator;
mod alert;
mod approval;
mod dialog;
mod files;
mod processes;
mod service;
mod services;
mod signature;
mod tls;
mod web;

pub use service::{quit, start};

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use doorman::{
    ACTIVITY_SOCKET, Action, Alert, Answer, AppPath, Connection, Countries, Country, DirectRule, Download, Firewall,
    Flow, Hostname, ListAddress, LocalClient, LocalListener, Moment, NotChanged, OlderConnection, Origin, Problems,
    Profiles, Protection, Question, Range, Router, RulesFile, Server, Signer, Stopped, StrictMode, System, WayOut,
    note_problems, problems_path, records_path, refuse_quic, rules_path,
};
use doorman_network::packet::{Ends, Protocol};
use doorman_network::routes::Prefix;
use doorman_network::windows::{
    Access, Blocked, Direct, Essential, Exchange, Look, Network, Obstacle, Opening, Program, Settings, State, Stop,
    interfaces, open_again,
};
use tokio::io::DuplexStream;
use tokio::net::{TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

use self::processes::Running;

/// The programs of VPNs that need help to reach their server. All others make a route to it themselves.
const VPNS: [&str; 1] = [r"C:\Program Files\WireGuard\wireguard.exe"];

struct ThisPc {
    network: Arc<Network>,
    /// The apps of the flows, by their numbers.
    apps: Mutex<HashMap<u64, AppPath>>,
    stop: Arc<Stop>,
}

impl System for ThisPc {
    async fn connect(&self, _: Option<IpAddr>, to: SocketAddr) -> io::Result<TcpStream> {
        self.network.connect(to, Vec::new()).await
    }

    /// Windows has numbers for them. The app's own address is always the one of Doorman's adapter.
    fn network(&self, _: Option<IpAddr>, to: SocketAddr) -> Option<String> {
        self.network.way_to(to).map(|adapter| adapter.to_string())
    }

    fn is_own_address(&self, address: IpAddr) -> bool {
        own_addresses().contains(&address)
    }

    fn signer(&self, origin: &Origin) -> Signer {
        signature::signer(origin.app.as_str())
    }

    /// Other programs of the same user can have the menu do what they want. So this only decides whether the question for an
    /// approval names the program that asks. The question always comes.
    fn own_app(&self, client: &LocalClient) -> Option<[u32; 8]> {
        let process = process_of(client)?;
        processes::is_menu(process).then_some([process; 8])
    }

    fn ask(
        &self,
        connection: &Connection,
        origin: &Origin,
        signer: &Signer,
        is_settled: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        alert::ask(&Alert::new(connection, origin, signer), is_settled)
    }

    fn ask_about_signer(&self, app: &AppPath, before: &Signer, now: &Signer) -> Option<Action> {
        alert::ask(&Alert::about_signer(app, before, now), &|| false).map(|answer| answer.action)
    }

    fn approve(&self, session: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged> {
        approval::approve(session, question, is_over)
    }

    fn quit(&self) -> io::Result<()> {
        self.stop.set();
        Ok(())
    }

    fn uninstall(&self, _: bool) -> io::Result<()> {
        uninstall(false)
    }

    fn is_app_gone(&self) -> bool {
        false
    }

    fn tell(&self, title: &str, text: &str, is_over: Box<dyn Fn() -> bool + Send>) {
        alert::tell(title, text, is_over);
    }

    fn log(&self, message: &str) {
        log(message);
    }

    fn log_problem(&self, problem: &str, details: &str) {
        log_problem(problem, details);
    }

    fn now(&self) -> Moment {
        Moment::now()
    }

    fn free_space(&self) -> io::Result<u64> {
        files::free_space(&records_path())
    }

    fn routers(&self) -> Vec<Router> {
        let ways = self.network.ways_out().into_iter();
        ways.filter_map(|way| interfaces::card_of(way.router, way.interface).map(Router::from)).collect()
    }

    fn way_out(&self) -> Option<WayOut> {
        let ways = self.network.ways_out().into_iter();
        let mut ways = ways.filter_map(|way| match way.router {
            IpAddr::V4(router) => Some(WayOut { interface: way.interface as u16, router }),
            IpAddr::V6(_) => None,
        });
        ways.next()
    }

    fn is_running(&self, app: &AppPath) -> bool {
        processes::is_running(app)
    }

    fn started_by(&self, client: &LocalClient) -> String {
        process_of(client).map(processes::with_origin).unwrap_or_default()
    }

    fn addresses(&self, host: &Hostname) -> io::Result<Vec<IpAddr>> {
        Ok((host.as_str(), 0).to_socket_addrs()?.map(|address| address.ip()).collect())
    }

    fn page(&self, address: &str) -> io::Result<Vec<u8>> {
        web::page(address)
    }

    /// They pass Doorman's network, which knows their apps already.
    fn flows(&self) -> io::Result<Vec<Flow>> {
        let exchanges = self.network.exchanges();
        let app = |exchange: &Exchange| Some((exchange.id, app_of(exchange.app.clone()?)?));
        *self.apps.lock().unwrap() = exchanges.iter().filter_map(app).collect();
        let counted = exchanges.iter().map(|exchange| {
            let flow = Flow { id: exchange.id, bytes: exchange.bytes, ..flow_between(exchange.ends) };
            Flow { counts: !flow.is_local(), ..flow }
        });
        Ok(counted.collect())
    }

    fn app_of(&self, flow: &Flow) -> Option<AppPath> {
        self.apps.lock().unwrap().get(&flow.id).cloned()
    }

    fn udp_ports(&self, app: &AppPath) -> io::Result<BTreeSet<u16>> {
        let open = Look::default().udp_ports().into_iter();
        Ok(open.filter_map(|(program, port)| (app_of(program)? == *app).then_some(port)).collect())
    }

    fn server_at(&self, address: SocketAddr) -> Option<Server> {
        let program = Look::default().server_at(address)?;
        Some(Server { process: program.process.cast_signed(), app: program.path.parse().ok()? })
    }

    fn country(&self, address: IpAddr) -> Option<Country> {
        Countries::shipped().find(address)
    }

    async fn connect_tls(&self, address: SocketAddr, name: String) -> io::Result<DuplexStream> {
        tls::connect(self.connect(None, address).await?, &name).await
    }

    fn older_connections(&self) -> io::Result<Vec<OlderConnection>> {
        let older = self.network.older_connections().into_iter().filter_map(|(program, ends)| {
            Some(OlderConnection { app: app_of(program)?, local: ends.source, remote: ends.destination })
        });
        Ok(older.collect())
    }

    fn download(&self, address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
        web::download(address, known)
    }
}

/// The process that asks.
fn process_of(client: &LocalClient) -> Option<u32> {
    let mut process = 0;
    // SAFETY: the pipe is open, and Windows fills the number.
    let result = unsafe { GetNamedPipeClientProcessId(client.as_raw_handle(), &mut process) };
    (result != 0).then_some(process)
}

fn app_of(program: Program) -> Option<AppPath> {
    processes::app_behind(program).path.parse().ok()
}

fn flow_between(Ends { source, destination }: Ends) -> Flow {
    Flow { id: 0, interface: String::new(), local: source, remote: destination, bytes: 0, counts: false }
}

/// Has the network let nothing more of this through.
fn cut_off(network: &Network, Stopped { flows, connections }: &Stopped) {
    network.stop_ports(flows.values().flatten().map(|flow| flow.local.port()).collect());
    let ends = connections.iter().map(|older| Ends { source: older.local, destination: older.remote });
    network.end_older(&ends.collect::<Vec<_>>());
}

/// Runs until somebody stops the service, or presses Control-C in a terminal.
pub fn run(rules: RulesFile) -> io::Result<()> {
    doorman_network::log::on_problem(log_problem);
    let stop = Arc::new(Stop::new()?);
    let ended = stop.clone();
    let work = move |on_ready: &dyn Fn()| note_problems(log_problem, || run_firewall(rules, &ended, on_ready));
    let result = service::run(work, stop);
    doorman_network::log::finish();
    result
}

fn run_firewall(rules: RulesFile, stop: &Arc<Stop>, on_ready: &dyn Fn()) -> io::Result<()> {
    rules.load()?; // stops here if the file has a mistake
    let records = records_path();
    files::make_folder(rules_path().parent().expect("it is in a folder"))?;
    files::make_private_folder(&records)?;
    let _lock = lock(&records)?;
    if files::has_restarted()? {
        Profiles::new(rules.path()).end_rules_until_restart()?;
    }

    let runtime = Runtime::new()?;
    let quic = runtime.block_on(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)))?;
    let settings = Settings {
        vpns: VPNS.map(String::from).to_vec(),
        quic_refuser: Some(quic.local_addr()?),
        folder: records.clone(),
        ..Settings::default()
    };
    let network = Arc::new(Network::new(settings, runtime.handle().clone())?);
    network.be_strict(StrictMode::is_on(rules.path()));
    runtime.spawn(essential(follow_strict_mode(rules.path().to_path_buf(), network.clone())));
    let system = ThisPc { network: network.clone(), apps: Mutex::default(), stop: stop.clone() };
    let firewall = Arc::new(Firewall::new(system, rules, records));
    let mut switch = firewall.switch();
    network.turn(*switch.borrow_and_update());
    let switched = network.clone();
    runtime.spawn(async move {
        while switch.changed().await.is_ok() {
            switched.turn(*switch.borrow_and_update());
        }
    });
    let (mut stopped, stopping) = (firewall.stopped(), network.clone());
    runtime.spawn(async move {
        while stopped.changed().await.is_ok() {
            cut_off(&stopping, &stopped.borrow_and_update());
        }
    });
    let deciding = firewall.clone();
    network.on_call(move |program, ends| {
        let app = program.cloned().and_then(app_of);
        app.is_none_or(|app| deciding.allows_call(&app, &flow_between(ends)))
    });
    let (mut changes, asking) = (firewall.rule_changes(), network.clone());
    runtime.spawn(async move {
        while changes.changed().await.is_ok() {
            asking.ask_again();
        }
    });
    let noting = firewall.clone();
    network.on_blocked(move |Blocked { app, ends, is_udp }| {
        // Windows' filter writes the path in small letters.
        let path = fs::canonicalize(&app).map_or(app, |path| path.display().to_string());
        let Ok(app) = path.parse::<AppPath>() else { return };
        // If the program still has the socket, that says more, such as for a web view.
        let protocol = if is_udp { Protocol::Udp } else { Protocol::Tcp };
        let with_socket = Look::default().program_with(protocol, ends).and_then(app_of);
        noting.note_blocked(with_socket.unwrap_or(app), ends.destination, is_udp);
    });
    runtime.spawn(essential(restrict_direct(firewall.clone(), network.clone())));
    runtime.spawn(essential(watch_protection(firewall.clone(), network.state())));
    runtime.spawn(essential(answer_requests(firewall.clone())));
    runtime.spawn(essential(firewall.clone().watch()));
    runtime.spawn(essential(firewall.clone().watch_flows()));
    runtime.spawn(essential(firewall.clone().keep_blocklists()));
    runtime.spawn(essential(refuse_quic(quic)));
    let ready = || {
        log("started");
        on_ready();
    };
    let guarding = firewall.clone();
    let pass = move |app, opening: Opening| {
        guarding.clone().handle(app, opening.ends.source, move || processes::origin(opening))
    };
    let result = network.run(stop, ready, pass);
    firewall.save();
    log("stopped");
    runtime.shutdown_background();
    result
}

/// If this part fails, the program ends with it.
async fn essential<T>(part: impl Future<Output = T>) -> T {
    let _essential = Essential;
    part.await
}

/// A running firewall notices it by itself. After a crash, nobody else could open the network again.
pub fn end_strict_mode() -> io::Result<()> {
    let Ok(_lock) = lock(&records_path()) else { return Ok(()) };
    open_again()
}

/// Only one firewall can run. A second one would lead all connections to itself, and nowhere when it stops.
fn lock(records: &Path) -> io::Result<File> {
    let lock = File::create(records.join("lock"))?;
    lock.try_lock().map_err(|_| io::Error::other("Doorman is already running"))?;
    Ok(lock)
}

async fn follow_strict_mode(rules: PathBuf, network: Arc<Network>) {
    loop {
        sleep(Duration::from_secs(1)).await;
        network.be_strict(StrictMode::is_on(&rules));
    }
}

/// Tells people when something keeps the connections of apps from Doorman, and when that is over. Some of it only lasts a moment,
/// such as when a VPN connects.
async fn watch_protection(firewall: Arc<Firewall<ThisPc>>, mut state: watch::Receiver<State>) {
    const LONGEST_MOMENT: Duration = Duration::from_secs(5);
    loop {
        let protection = protection(&state.borrow_and_update());
        let has_changed = match protection {
            Protection::Everything => false,
            _ => timeout(LONGEST_MOMENT, state.changed()).await.is_ok(),
        };
        if !has_changed {
            firewall.note_protection(protection);
            if state.changed().await.is_err() {
                return;
            }
        }
    }
}

fn protection(State { access, obstacle }: &State) -> Protection {
    let obstacle = match obstacle {
        Some(Obstacle::Filter(name)) => doorman::Obstacle::Program(name.clone()),
        Some(Obstacle::Forwarding) => doorman::Obstacle::Sharing,
        None => doorman::Obstacle::Unknown,
    };
    match access {
        Access::Open | Access::Off => Protection::Everything,
        Access::Aside => Protection::OnlyApps(obstacle),
        Access::Closed => Protection::Nothing(obstacle),
    }
}

/// Not everything passes Doorman, such as what goes to devices nearby. So Windows' own filter gets the rules for it: whenever
/// they change, and also when another program starts that they could be about.
async fn restrict_direct(firewall: Arc<Firewall<ThisPc>>, network: Arc<Network>) {
    let (mut changes, mut running, mut are_rules_new) = (firewall.rule_changes(), Running::default(), true);
    loop {
        changes.borrow_and_update();
        if !firewall.restricts_direct() {
            network.restrict_direct(Vec::new());
            are_rules_new = changes.changed().await.is_ok();
            continue;
        }
        let are_programs_new;
        (are_programs_new, running) = spawn_blocking(|| (running.look(), running)).await.unwrap_or_default();
        if are_rules_new || are_programs_new {
            let rules = firewall.direct_rules(&running.programs()).into_iter();
            network.restrict_direct(rules.flat_map(|rule| direct(rule, running.web_views())).collect());
        }
        are_rules_new = timeout(Duration::from_secs(1), changes.changed()).await.is_ok();
    }
}

/// Windows' filter knows only the program of a connection. All web views share one, so each app has them by the ports that
/// they use in calls.
fn direct(rule: DirectRule, web_views: &BTreeSet<(AppPath, u16)>) -> Vec<Direct> {
    let prefix = |range: Range| Prefix::new(range.start(), range.length());
    let Some(to) = rule.range.map_or(Some(None), |range| prefix(range).map(Some)) else { return Vec::new() };
    let is_about = |app: &AppPath| rule.programs.as_ref().is_some_and(|programs| programs.contains(app));
    let ports: Vec<u16> = web_views.iter().filter(|(app, _)| is_about(app)).map(|(_, port)| *port).collect();
    let for_programs = Direct {
        blocks: rule.action == Action::Block,
        programs: rule.programs.map(|programs| programs.iter().map(AppPath::to_string).collect()),
        from_ports: Vec::new(),
        to,
        port: rule.port,
        is_only_udp: rule.is_for_calls,
        is_only_nearby: rule.is_only_nearby,
    };
    let for_web_views = Direct { programs: None, from_ports: ports, is_only_udp: true, ..for_programs.clone() };
    let has_some = !for_web_views.from_ports.is_empty();
    [Some(for_programs), has_some.then_some(for_web_views)].into_iter().flatten().collect()
}

/// Any program can take the name for requests while Doorman doesn't run. That must not keep the firewall from its work.
async fn answer_requests(firewall: Arc<Firewall<ThisPc>>) {
    loop {
        match LocalListener::bind(ACTIVITY_SOCKET) {
            Ok(requests) => firewall.clone().answer_requests(requests).await,
            Err(error) => log_problem(&format!("another program has the place for commands: {error}"), ""),
        }
        sleep(Duration::from_secs(5)).await;
    }
}

fn log(message: &str) {
    doorman_network::log!("{message}");
}

/// For what shouldn't happen. A report of a problem has the latest of it, without the details.
fn log_problem(problem: &str, details: &str) {
    static TURN: Mutex<()> = Mutex::new(());
    log(&if details.is_empty() { problem.to_string() } else { format!("{problem} ({details})") });
    let _turn = TURN.lock();
    let _ = Problems::new(problems_path()).add(Moment::now(), problem); // the firewall goes on, whatever becomes of this
}

/// Those that say something about this PC.
pub fn own_addresses() -> Vec<IpAddr> {
    let addresses = interfaces::own_addresses().unwrap_or_default().into_iter().map(|(_, address)| address);
    addresses.filter(|address| !address.is_loopback()).collect()
}

pub use web::page;

pub fn uninstall(_: bool) -> io::Result<()> {
    Err(io::Error::other("Doorman has no installer for Windows yet"))
}

/// Windows shows the name of the program, and not what it is for.
pub fn ask_administrator(_: &str, words: &[&str]) -> io::Result<String> {
    administrator::run(words).map(|()| String::new())
}
