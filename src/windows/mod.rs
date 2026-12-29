//! The firewall on Windows. Its network leads new connections here, and says which app has made them.

mod files;
mod processes;
mod service;

pub use service::{quit, start};

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use doorman::{
    ACTIVITY_SOCKET, Action, Answer, AppPath, Check, Connection, Countries, Country, Download, Firewall, Flow,
    Hostname, ListAddress, LocalClient, LocalListener, Moment, NotChanged, OlderConnection, Origin, Problems, Profiles,
    Question, Router, RulesFile, Server, Signer, System, Unverified, WayOut, countries_path, note_problems,
    problems_path, records_path, refuse_quic, rules_path,
};
use doorman_network::windows::{Network, Opening, Settings, Stop, interfaces};
use tokio::io::DuplexStream;
use tokio::net::{TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::time::sleep;
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

/// The programs of VPNs that need help to reach their server. All others make a route to it themselves.
const VPNS: [&str; 1] = [r"C:\Program Files\WireGuard\wireguard.exe"];
/// As in most networks.
const MTU: u32 = 1500;

struct ThisPc {
    network: Arc<Network>,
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

    fn signer(&self, _: &Origin) -> Signer {
        Unverified::Unavailable { check: Check::Process, code: 0 }.into()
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
        Vec::new()
    }

    fn way_out(&self) -> Option<WayOut> {
        None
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

    fn page(&self, _: &str) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn flows(&self) -> io::Result<Vec<Flow>> {
        Ok(Vec::new())
    }

    fn app_of(&self, _: &Flow) -> Option<AppPath> {
        None
    }

    fn udp_ports(&self, _: &AppPath) -> io::Result<BTreeSet<u16>> {
        Ok(BTreeSet::new())
    }

    fn server_at(&self, _: SocketAddr) -> Option<Server> {
        None
    }

    /// Reads the table when someone needs it for the first time.
    fn country(&self, address: IpAddr) -> Option<Country> {
        static TABLE: OnceLock<Countries> = OnceLock::new();
        TABLE.get_or_init(|| Countries::load(countries_path()).unwrap_or_default()).find(address)
    }

    async fn connect_tls(&self, _: SocketAddr, _: String) -> io::Result<DuplexStream> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn older_connections(&self) -> io::Result<Vec<OlderConnection>> {
        Ok(Vec::new())
    }

    fn download(&self, _: &ListAddress, _: Option<&str>) -> io::Result<Download> {
        Err(io::ErrorKind::Unsupported.into())
    }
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
    let network = Arc::new(Network::new(Settings {
        vpns: VPNS.map(String::from).to_vec(),
        quic_refuser: Some(quic.local_addr()?),
        mtu: MTU,
        folder: records.clone(),
        ..Settings::default()
    })?);
    let system = ThisPc { network: network.clone(), stop: stop.clone() };
    let firewall = Arc::new(Firewall::new(system, rules, records));
    let mut switch = firewall.switch();
    network.turn(*switch.borrow_and_update());
    let switched = network.clone();
    runtime.spawn(async move {
        while switch.changed().await.is_ok() {
            switched.turn(*switch.borrow_and_update());
        }
    });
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
    let result = network.run(runtime.handle(), stop, ready, pass);
    firewall.save();
    log("stopped");
    runtime.shutdown_background();
    result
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
