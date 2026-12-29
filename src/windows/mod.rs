//! The firewall on Windows. Its network leads new connections here, and says which app has made them.

mod files;
mod processes;
mod service;
mod signature;
mod tls;
mod web;

pub use service::{quit, start};

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use doorman::{
    ACTIVITY_SOCKET, Action, Answer, AppPath, Connection, Countries, Country, Download, Firewall, Flow, Hostname,
    ListAddress, LocalClient, LocalListener, Moment, NearbyRule, NotChanged, OlderConnection, Origin, Problems,
    Profiles, Question, Range, Router, RulesFile, Server, Signer, Stopped, System, WayOut, countries_path,
    note_problems, problems_path, records_path, refuse_quic, rules_path,
};
use doorman_network::packet::Ends;
use doorman_network::routes::Prefix;
use doorman_network::windows::{BlockedNearby, Exchange, Look, Nearby, Network, Opening, Settings, Stop, interfaces};
use tokio::io::DuplexStream;
use tokio::net::{TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

/// The programs of VPNs that need help to reach their server. All others make a route to it themselves.
const VPNS: [&str; 1] = [r"C:\Program Files\WireGuard\wireguard.exe"];
/// As in most networks.
const MTU: u32 = 1500;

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

    fn own_app(&self, _: &LocalClient) -> Option<[u32; 8]> {
        None
    }

    fn ask(&self, _: &Connection, _: &Origin, _: &Signer, _: &dyn Fn() -> bool) -> Option<Answer> {
        None
    }

    fn ask_about_signer(&self, _: &AppPath, _: &Signer, _: &Signer) -> Option<Action> {
        None
    }

    fn approve(&self, _: Option<u32>, _: &Question, _: &dyn Fn() -> bool) -> Result<(), NotChanged> {
        Err(NotChanged::Problem("Open the terminal as an administrator, and try again.".to_string()))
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

    fn tell(&self, title: &str, text: &str, _: Box<dyn Fn() -> bool + Send>) {
        log(&format!("{title}: {text}"));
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
        let mut process = 0;
        // SAFETY: the pipe is open, and Windows fills the number.
        let result = unsafe { GetNamedPipeClientProcessId(client.as_raw_handle(), &mut process) };
        if result == 0 { String::new() } else { processes::with_origin(process) }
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
        let app = |exchange: &Exchange| Some((exchange.id, exchange.app.as_ref()?.path.parse().ok()?));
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
        Ok(open.filter(|(program, _)| program.path.parse().as_ref() == Ok(app)).map(|(_, port)| port).collect())
    }

    fn server_at(&self, address: SocketAddr) -> Option<Server> {
        let program = Look::default().server_at(address)?;
        Some(Server { process: program.process.cast_signed(), app: program.path.parse().ok()? })
    }

    /// Reads the table when someone needs it for the first time.
    fn country(&self, address: IpAddr) -> Option<Country> {
        static TABLE: OnceLock<Countries> = OnceLock::new();
        TABLE.get_or_init(|| Countries::load(countries_path()).unwrap_or_default()).find(address)
    }

    async fn connect_tls(&self, address: SocketAddr, name: String) -> io::Result<DuplexStream> {
        tls::connect(self.connect(None, address).await?, &name).await
    }

    fn older_connections(&self) -> io::Result<Vec<OlderConnection>> {
        let older = self.network.older_connections().into_iter().filter_map(|(program, ends)| {
            Some(OlderConnection { app: program.path.parse().ok()?, local: ends.source, remote: ends.destination })
        });
        Ok(older.collect())
    }

    fn download(&self, address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
        web::download(address, known)
    }
}

fn flow_between(Ends { source, destination }: Ends) -> Flow {
    Flow { id: 0, interface: String::new(), local: source, remote: destination, bytes: 0, counts: false }
}

/// Has the network let nothing more of this through.
fn cut_off(network: &Network, Stopped { flows, connections }: &Stopped) {
    let flows: Vec<Flow> = flows.values().flatten().cloned().collect();
    let is_empty = flows.is_empty();
    let stops = move |ends: Ends| {
        let mut on_port = flows.iter().filter(|flow| flow.local.port() == ends.source.port());
        on_port.any(|flow| flow.shares_way_with(&flow_between(ends)))
    };
    network.stop_exchanges(if is_empty { None } else { Some(Box::new(stops)) });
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
    // A second copy would lead all connections to itself, and nowhere when it stops.
    let lock = File::create(records.join("lock"))?;
    lock.try_lock().map_err(|_| io::Error::other("Doorman is already running"))?;
    if files::has_restarted()? {
        Profiles::new(rules.path()).end_rules_until_restart()?;
    }

    let runtime = Runtime::new()?;
    let quic = runtime.block_on(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)))?;
    let settings = Settings {
        vpns: VPNS.map(String::from).to_vec(),
        quic_refuser: Some(quic.local_addr()?),
        mtu: MTU,
        folder: records.clone(),
        ..Settings::default()
    };
    let network = Arc::new(Network::new(settings, runtime.handle().clone())?);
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
    let noting = firewall.clone();
    network.on_nearby(move |BlockedNearby { app, ends, is_udp }| {
        let Ok(app) = app.parse::<AppPath>() else { return };
        // Windows' filter writes the path in small letters. The process has it as people know it.
        let known = processes::programs().into_iter().find(|program| *program == app);
        noting.note_nearby(known.unwrap_or(app), ends.destination, is_udp);
    });
    runtime.spawn(restrict_nearby(firewall.clone(), network.clone()));
    runtime.spawn(answer_requests(firewall.clone()));
    runtime.spawn(firewall.clone().watch());
    runtime.spawn(firewall.clone().watch_flows());
    runtime.spawn(firewall.clone().keep_blocklists());
    runtime.spawn(refuse_quic(quic));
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

/// What goes to devices nearby doesn't pass Doorman. So Windows' own filter gets the rules for it: whenever they change, and
/// also when another program starts that they could be about.
async fn restrict_nearby(firewall: Arc<Firewall<ThisPc>>, network: Arc<Network>) {
    let mut changes = firewall.rule_changes();
    loop {
        changes.borrow_and_update();
        if !firewall.restricts_nearby() {
            network.restrict_nearby(Vec::new());
            let _ = changes.changed().await;
            continue;
        }
        let programs = spawn_blocking(processes::programs).await.unwrap_or_default();
        network.restrict_nearby(firewall.nearby(&programs).into_iter().filter_map(nearby).collect());
        let _ = timeout(Duration::from_secs(1), changes.changed()).await;
    }
}

fn nearby(rule: NearbyRule) -> Option<Nearby> {
    let prefix = |range: Range| Prefix::new(range.start(), range.length());
    Some(Nearby {
        blocks: rule.action == Action::Block,
        programs: rule.programs.map(|programs| programs.iter().map(AppPath::to_string).collect()),
        to: rule.range.map_or(Some(None), |range| prefix(range).map(Some))?,
        port: rule.port,
        is_only_udp: rule.is_for_calls,
    })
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

pub fn uninstall(_: bool) -> io::Result<()> {
    Err(io::Error::other("Doorman has no installer for Windows yet"))
}

/// Windows shows no question of a command. So someone has to open the terminal as an administrator.
pub fn ask_administrator(_: &str, _: &[&str]) -> io::Result<String> {
    Err(io::Error::other("Open the terminal as an administrator, and try again."))
}
