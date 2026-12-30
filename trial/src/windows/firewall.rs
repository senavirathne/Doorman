//! Doorman on Windows, as far as the trial needs it: decides about the connections of the apps, and passes them on.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use doorman_network::log;
use doorman_network::packet::Ends;
use doorman_network::windows::filter::Watch;
use doorman_network::windows::{self, Network, Opening, Stop};
use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::runtime::Runtime;
use tokio::time::timeout_at;

use crate::doorman::quic::refuse_quic;
use crate::doorman::requested_host::requested_host;
use crate::doorman::throttle::{Pace, Throttles};
use crate::rules::{self, Rules};
use crate::{Hostname, SpeedLimit};

const STOP: &str = "Global\\DoormanTrialStop";
/// On these ports, apps speak first, and say which site they want.
const SITES: [u16; 4] = [80, 443, 8080, 8443];
/// On a PC with too much to do, it can take a second until an app says that. After this time, its site stays unknown.
const LONGEST_SILENCE: Duration = Duration::from_secs(5);
/// Of the programs that Windows' filter has reported, until somebody asks for them.
const MOST_REPORTS: usize = 100_000;

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub rules: Rules,
    pub network: windows::Settings,
    pub refuses_quic: bool,
    /// The paths of programs that may not use the network at all.
    pub blocked_apps: BTreeSet<String>,
    pub is_strict: bool,
    /// So long it is on, then off, and so on.
    pub turns: Option<Duration>,
    /// So long at most, for tests.
    pub time: Option<Duration>,
}

pub fn run(settings: Settings, on_ready: impl FnOnce()) -> io::Result<()> {
    let Settings { rules, mut network, refuses_quic, blocked_apps, is_strict, turns, time } = settings;
    let (runtime, stop) = (Runtime::new()?, Arc::new(Stop::with_name(STOP)?));
    if refuses_quic {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        network.quic_refuser = Some(socket.local_addr()?);
        let _inside = runtime.enter();
        runtime.spawn(refuse_quic(tokio::net::UdpSocket::from_std(socket)?));
    }
    if time.is_some() {
        let stop = stop.clone();
        thread::spawn(move || {
            stop.wait(time);
            stop.set();
        });
    }
    let network = Arc::new(Network::new(network, runtime.handle().clone())?);
    network.block(blocked_apps);
    network.be_strict(is_strict);
    if let Some(turn) = turns {
        let network = network.clone();
        thread::spawn(move || {
            for is_on in [false, true].into_iter().cycle() {
                thread::sleep(turn);
                network.turn(is_on);
            }
        });
    }
    let firewall =
        Arc::new(Firewall { rules, network: network.clone(), throttles: Mutex::default(), reported: Mutex::default() });
    let reporting = firewall.clone();
    let watch = Watch::new(true, move |decided| {
        let mut reported = reporting.reported.lock().unwrap();
        if decided.is_allowed && reported.len() < MOST_REPORTS {
            reported.insert(decided.ends, (decided.app, Instant::now()));
        }
    })?;
    let result = network.run(&stop, on_ready, move |app, opening| firewall.clone().pass(app, opening));
    drop(watch);
    runtime.shutdown_timeout(Duration::from_millis(500));
    result
}

/// Lets a running one end in the usual way.
pub fn stop() -> io::Result<()> {
    Stop::of_another(STOP).map(|stop| stop.set())
}

struct Firewall {
    rules: Rules,
    network: Arc<Network>,
    throttles: Mutex<Throttles>,
    /// The program of each new connection, as Windows' filter has reported it, and when. This is only for the log.
    reported: Mutex<HashMap<Ends, (String, Instant)>>,
}

/// How a connection has done, for the log.
#[derive(Default)]
struct Record {
    connected: OnceLock<Duration>,
    answered: OnceLock<Duration>,
    to_server: Direction,
    to_app: Direction,
}

#[derive(Default)]
struct Direction {
    bytes: AtomicU64,
    /// So many milliseconds Doorman had to wait at most until it got something, and until the other side took it.
    longest_silence: AtomicU64,
    longest_wait: AtomicU64,
}

impl Direction {
    fn passed(&self, bytes: usize) {
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let [silence, wait] = [&self.longest_silence, &self.longest_wait].map(|it| it.load(Ordering::Relaxed));
        write!(to, "waited {silence} ms for data and {wait} ms to pass it on")
    }
}

impl Firewall {
    async fn pass(self: Arc<Self>, mut app: TcpStream, opening: Opening) {
        let Opening { ends, app: program, start, search } = opening;
        let path = program.map(|program| program.path);
        let accepted = start.elapsed();
        let mut first = Vec::new();
        let is_for_site = SITES.contains(&ends.destination.port());
        let site = if is_for_site { rules::known(site(&mut app, &mut first).await) } else { None };
        let named = start.elapsed();
        let record = Record::default();
        let result = if is_for_site && self.rules.blocks(site.as_ref()) {
            Err("blocked".to_string())
        } else {
            let limits = self.rules.limits_for(path.as_deref(), site.as_ref());
            let length = first.len();
            let connecting = async {
                let server = self.network.connect(ends.destination, first).await?;
                record.to_server.passed(length);
                let _ = record.connected.set(start.elapsed());
                Ok(server)
            };
            let on_answer = || {
                let _ = record.answered.set(start.elapsed());
            };
            let result = self.pass_on(&mut app, connecting, &limits, &record, on_answer).await;
            result.map_err(|error| format!("ended: {error}"))
        };
        if result.is_err() {
            let _ = SockRef::from(&app).set_linger(Some(Duration::ZERO)); // the app notices it at once
        }
        drop(app);
        let result = result.map_or_else(|reason| reason, |()| "allowed".to_string());
        let time = start.elapsed();
        let reported = self.report(&ends).await;
        log!(
            "tcp\t{}\t{}\t{}\t{}\t{result}\t{}\t{}\t{} ms\t{}\tapp {:.1}, accepted {:.1}, site {:.1}, connected {:.1}, answered {:.1} ms\tto the server: {}; to the app: {}\tfrom port {}",
            path.as_deref().unwrap_or("?"),
            reported.as_ref().map_or("?", |(app, _)| app),
            site.as_ref().map_or("?".to_string(), Hostname::to_string),
            ends.destination,
            record.to_server.bytes.load(Ordering::Relaxed),
            record.to_app.bytes.load(Ordering::Relaxed),
            time.as_millis(),
            reported.as_ref().map_or("no report".into(), |(_, at)| {
                format!("reported after {} ms", at.saturating_duration_since(start).as_millis())
            }),
            search.as_secs_f64() * 1e3,
            accepted.as_secs_f64() * 1e3,
            named.as_secs_f64() * 1e3,
            record.connected.get().copied().unwrap_or_default().as_secs_f64() * 1e3,
            record.answered.get().copied().unwrap_or_default().as_secs_f64() * 1e3,
            record.to_server,
            record.to_app,
            ends.source.port(),
        );
    }

    /// It can take more than a second until Windows' filter reports a connection, so this waits for up to five.
    async fn report(&self, ends: &Ends) -> Option<(String, Instant)> {
        const LONGEST: Duration = Duration::from_secs(5);
        let end = Instant::now() + LONGEST;
        loop {
            let report = self.reported.lock().unwrap().remove(ends);
            if report.is_some() || Instant::now() > end {
                return report;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn pass_on(
        &self,
        app: &mut TcpStream,
        server: impl Future<Output = io::Result<TcpStream>>,
        limits: &[&SpeedLimit],
        record: &Record,
        on_answer: impl FnOnce(),
    ) -> io::Result<()> {
        let mut server = server.await?;
        app.set_nodelay(true)?;

        let pace = Pace::default();
        pace.set(limits.iter().map(|limit| self.throttles.lock().unwrap().get(limit)).collect());
        let ((from_app, to_app), (from_server, to_server)) = (app.split(), server.split());
        tokio::try_join!(
            copy(from_app, to_server, &pace, &record.to_server, || ()),
            copy(from_server, to_app, &pace, &record.to_app, on_answer),
        )?;
        Ok(())
    }
}

/// The site that an app asks for in its first bytes.
async fn site(app: &mut TcpStream, first: &mut Vec<u8>) -> Option<Hostname> {
    const MOST: usize = 64 << 10;
    let end = tokio::time::Instant::now() + LONGEST_SILENCE;
    while first.len() < MOST {
        match timeout_at(end, app.read_buf(first)).await {
            Ok(Ok(length)) if length > 0 => {
                if let Ok(site) = requested_host(first) {
                    return site;
                }
            }
            _ => return None,
        }
    }
    None
}

async fn copy(
    mut from: ReadHalf<'_>,
    mut to: WriteHalf<'_>,
    pace: &Pace,
    direction: &Direction,
    on_first: impl FnOnce(),
) -> io::Result<()> {
    const MOST: usize = 64 << 10; // with more, an app would wait longer until it can go on
    let mut block = vec![0; 16 << 10];
    let mut on_first = Some(on_first);
    loop {
        let room = pace.portion().min(block.len());
        let start = Instant::now();
        let length = from.read(&mut block[..room]).await?;
        if let Some(on_first) = on_first.take() {
            on_first();
        } else {
            direction.longest_silence.fetch_max(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        if length == 0 {
            return to.shutdown().await;
        }
        pace.pass(length).await;
        let start = Instant::now();
        to.write_all(&block[..length]).await?;
        direction.longest_wait.fetch_max(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        direction.passed(length);
        if length == block.len() && length < MOST {
            block = vec![0; length * 2]; // most connections never need so much
        }
    }
}
