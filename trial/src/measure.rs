//! Measures a network the way that apps feel it.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, ScopedJoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use socket2::SockRef;

use crate::server::{ECHO, WEB};

const CONNECTIONS: usize = 4;
/// A web page opens many connections at once.
const CONNECTIONS_OF_A_PAGE: usize = 50;
/// Each connection needs a moment until it is as fast as the line.
const RUN_UP: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Measurement {
    pub idle: Delays,
    /// On an idle line, while other programs keep the whole processor busy.
    pub busy: Delays,
    /// Until a new connection is open.
    pub connecting: Delays,
    /// Until it has its first answer.
    pub new_connections: Delays,
    /// Until each connection of a page has its first answer.
    pub page: Delays,
    pub download: Load,
    pub upload: Load,
    /// Both directions at once: with small packets, and with a video call. None if the test network can't do that.
    pub both: Option<Load>,
    pub call: Option<Load>,
}

/// What a full line leaves for something else, such as a game.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Load {
    /// In Mbit/s.
    pub download: f64,
    pub upload: f64,
    /// So long at most one of the downloads and uploads stood still, in milliseconds.
    pub standstill: f64,
    pub packets: Delays,
}

/// How long the answers took, in milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delays {
    pub median: f64,
    /// So long at most for 95 percent of them.
    pub slow: f64,
    pub sent: usize,
    pub lost: usize,
}

/// Takes about nine times as long. How two directions share a line varies most, so they get twice the time.
pub fn measure(server: IpAddr, time: Duration, has_both: bool) -> io::Result<Measurement> {
    let (small, small_for_both, call) = (small_packets(time), small_packets(2 * time), video_call(2 * time));
    let [connecting, new_connections] = named("new connections", connect(server, 100))?;
    Ok(Measurement {
        idle: named("idle", echo(server, &small))?,
        busy: named("busy processor", with_busy_processor(|| echo(server, &small)))?,
        connecting,
        new_connections,
        page: named("pages", pages(server, 20))?,
        download: named("download", fill(server, CONNECTIONS, 0, &small))?,
        upload: named("upload", fill(server, 0, CONNECTIONS, &small))?,
        both: has_both
            .then(|| named("both directions", fill(server, CONNECTIONS, CONNECTIONS, &small_for_both)))
            .transpose()?,
        call: has_both.then(|| named("a call", fill(server, CONNECTIONS, CONNECTIONS, &call))).transpose()?,
    })
}

/// As with a game or a compiler, each core has something to do all the time.
fn with_busy_processor<T>(work: impl FnOnce() -> T) -> T {
    let is_over = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    std::hint::black_box((0..10_000_u64).fold(1, |sum: u64, number| sum.rotate_left(5) ^ number));
                }
            });
        }
        thread::sleep(Duration::from_millis(500));
        let result = work();
        is_over.store(true, Ordering::Relaxed);
        result
    })
}

/// An error should say what was going on.
fn named<T>(what: &str, result: io::Result<T>) -> io::Result<T> {
    result.map_err(|error| io::Error::new(error.kind(), format!("{what}: {error}")))
}

/// Only the small packets, while something else goes on.
pub fn answers(server: IpAddr, time: Duration) -> io::Result<Delays> {
    echo(server, &small_packets(time))
}

/// Apps that download so many bytes as fast as they can, and then stop reading for a while. The connections stay open.
pub fn pause(server: IpAddr, count: usize, bytes: usize, time: Duration) -> io::Result<()> {
    let connections = (0..count).map(|_| {
        let mut stream = TcpStream::connect((server, WEB))?;
        stream.write_all(b"GET /download HTTP/1.1\r\nHost: paused.example\r\n\r\n")?;
        let (mut block, mut left) = (vec![0; 256 << 10], bytes);
        while left > 0 {
            left = left.saturating_sub(stream.read(&mut block)?);
        }
        Ok(stream)
    });
    let connections = connections.collect::<io::Result<Vec<_>>>()?;
    println!("paused");
    thread::sleep(time);
    drop(connections);
    Ok(())
}

/// Apps that upload as fast as they can to a server that has stopped reading.
pub fn stall(server: IpAddr, count: usize, time: Duration) -> io::Result<()> {
    let connections = (0..count).map(|_| {
        let mut stream = TcpStream::connect((server, WEB))?;
        stream.write_all(b"POST /stall HTTP/1.1\r\nHost: stalled.example\r\n\r\n")?;
        stream.set_write_timeout(Some(Duration::from_millis(200)))?;
        let block = vec![b'x'; 256 << 10];
        while stream.write(&block).is_ok() {}
        Ok(stream)
    });
    let connections = connections.collect::<io::Result<Vec<_>>>()?;
    println!("stalled");
    thread::sleep(time);
    drop(connections);
    Ok(())
}

/// When to send a packet of which size.
type Plan = Vec<(Duration, usize)>;

/// As in a game: a hundred each second.
fn small_packets(time: Duration) -> Plan {
    every(Duration::from_millis(10), time).map(|at| (at, 160)).collect()
}

/// Thirty pictures each second, of five packets each, and the sound.
fn video_call(time: Duration) -> Plan {
    let pictures = every(Duration::from_micros(33_333), time).flat_map(|at| [(at, 1200); 5]);
    let mut plan: Plan = pictures.chain(every(Duration::from_millis(20), time).map(|at| (at, 200))).collect();
    plan.sort();
    plan
}

/// The simulated line moves at the ticks of this PC's clock, and a real one doesn't. So each packet comes at another moment
/// between two ticks. At the ticks, packets without Doorman would always come just before the line is full.
fn every(pause: Duration, time: Duration) -> impl Iterator<Item = Duration> {
    let moment = move |number: u32| pause * number + Duration::from_micros(u64::from(number) * 1236 % 2000);
    (0..).map(moment).take_while(move |at| *at < time)
}

/// `sleep` alone always ends at a tick.
fn wait_until(moment: Instant) {
    const TICK: Duration = Duration::from_millis(1);
    thread::sleep(moment.saturating_duration_since(Instant::now() + TICK));
    while Instant::now() < moment {
        std::hint::spin_loop();
    }
}

/// Fills the line with so many connections in each direction. Once it is full, the packets of the plan go over it, too.
fn fill(server: IpAddr, downloads: usize, uploads: usize, plan: &Plan) -> io::Result<Load> {
    let is_over = AtomicBool::new(false);
    thread::scope(|scope| {
        let downloads: Vec<_> = (0..downloads).map(|_| scope.spawn(|| download(server, &is_over))).collect();
        let uploads: Vec<_> = (0..uploads).map(|_| scope.spawn(|| upload(server, &is_over))).collect();
        thread::sleep(RUN_UP);
        let packets = echo(server, plan);
        is_over.store(true, Ordering::Relaxed);
        let mut standstill = 0_f64;
        let mut speed = |connections: Vec<ScopedJoinHandle<io::Result<(f64, Duration)>>>| -> io::Result<f64> {
            let mut sum = 0.0;
            for connection in connections {
                let (speed, longest) = connection.join().expect("no part of this panics")?;
                sum += speed;
                standstill = standstill.max(longest.as_secs_f64() * 1e3);
            }
            Ok(sum)
        };
        let (download, upload) = (speed(downloads)?, speed(uploads)?);
        Ok(Load { download, upload, standstill, packets: packets? })
    })
}

/// Tells about the longest time without any progress.
struct Progress {
    last: Instant,
    longest: Duration,
}

impl Progress {
    fn start() -> Self {
        Self { last: Instant::now(), longest: Duration::ZERO }
    }

    fn goes_on(&mut self) {
        self.longest = self.longest.max(self.last.elapsed());
        self.last = Instant::now();
    }
}

/// Returns the speed, and the longest standstill.
fn download(server: IpAddr, is_over: &AtomicBool) -> io::Result<(f64, Duration)> {
    let mut stream = TcpStream::connect((server, WEB))?;
    stream.set_read_timeout(Some(LONGEST))?;
    stream.write_all(b"GET /download HTTP/1.1\r\nHost: download.example\r\n\r\n")?;
    let (mut block, mut received, start) = (vec![0; 256 << 10], 0, Instant::now());
    let mut progress = Progress::start();
    while !is_over.load(Ordering::Relaxed) {
        received += stream.read(&mut block)? as u64;
        progress.goes_on();
    }
    Ok((mbits(received, start.elapsed()), progress.longest))
}

/// The same. The server says how fast the data has come. Here, it would only be on its way.
fn upload(server: IpAddr, is_over: &AtomicBool) -> io::Result<(f64, Duration)> {
    let mut stream = TcpStream::connect((server, WEB))?;
    SockRef::from(&stream).set_send_buffer_size(4 << 20)?; // else this would be what limits the speed
    stream.set_write_timeout(Some(LONGEST))?;
    stream.set_read_timeout(Some(LONGEST))?;
    stream.write_all(b"UPLOAD\r\n\r\n")?; // a firewall can't read this, as with most uploads, which are encrypted
    let (block, mut progress) = (vec![b'x'; 64 << 10], Progress::start());
    while !is_over.load(Ordering::Relaxed) {
        stream.write_all(&block)?;
        progress.goes_on();
    }
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let report = answer.rsplit("\r\n").next().unwrap_or_default();
    let mut numbers = report.split(' ').filter_map(|word| word.parse::<u64>().ok());
    match (numbers.next(), numbers.next()) {
        (Some(bytes), Some(micros)) => Ok((mbits(bytes, Duration::from_micros(micros)), progress.longest)),
        _ => Err(io::Error::other(format!("the server has answered “{report}”"))),
    }
}

/// Sends the packets of the plan. The server sends back each of them.
fn echo(server: IpAddr, plan: &Plan) -> io::Result<Delays> {
    let any: IpAddr = if server.is_ipv4() { [0u8; 4].into() } else { [0u16; 8].into() };
    let socket = UdpSocket::bind((any, 0))?;
    socket.connect((server, ECHO))?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let time = plan.last().map_or(Duration::ZERO, |(at, _)| *at);
    let start = Instant::now();
    thread::scope(|scope| {
        let sending = scope.spawn(|| -> io::Result<()> {
            for (at, size) in plan {
                wait_until(start + *at);
                let mut packet = [0; 1500];
                packet[..8].copy_from_slice(&(start.elapsed().as_nanos() as u64).to_be_bytes());
                socket.send(&packet[..*size])?;
            }
            Ok(())
        });
        let mut delays = Vec::new();
        let mut packet = [0; 2048];
        while delays.len() < plan.len() {
            match socket.recv(&mut packet) {
                Ok(_) => {
                    let sent = u64::from_be_bytes(*packet.first_chunk().expect("the packet is longer"));
                    delays.push(start.elapsed().saturating_sub(Duration::from_nanos(sent)));
                }
                Err(_) if start.elapsed() < time => (), // more are to come
                Err(_) => break,
            }
        }
        sending.join().expect("no part of this panics")?;
        if delays.is_empty() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no packet has come back"));
        }
        Ok(Delays::new(delays, plan.len()))
    })
}

fn connect(server: IpAddr, count: usize) -> io::Result<[Delays; 2]> {
    let (mut opened, mut answered) = (Vec::new(), Vec::new());
    for _ in 0..count {
        let start = Instant::now();
        let stream = TcpStream::connect(SocketAddr::new(server, WEB))?;
        opened.push(start.elapsed());
        if has_answer(stream, "connect.example")? {
            answered.push(start.elapsed());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok([opened, answered].map(|delays| Delays::new(delays, count)))
}

fn pages(server: IpAddr, count: usize) -> io::Result<Delays> {
    let mut delays = Vec::new();
    for _ in 0..count {
        let start = Instant::now();
        let connection = || has_answer(TcpStream::connect(SocketAddr::new(server, WEB))?, "page.example");
        let is_complete = thread::scope(|scope| {
            let connections: Vec<_> = (0..CONNECTIONS_OF_A_PAGE).map(|_| scope.spawn(connection)).collect();
            let mut answers = connections.into_iter().map(|it| it.join().expect("no part of this panics"));
            answers.try_fold(true, |all, answer| io::Result::Ok(answer? && all))
        })?;
        if is_complete {
            delays.push(start.elapsed());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(Delays::new(delays, count))
}

/// Asks for a page. Returns false if no answer comes.
fn has_answer(mut stream: TcpStream, name: &str) -> io::Result<bool> {
    stream.set_read_timeout(Some(LONGEST))?;
    stream.write_all(format!("GET / HTTP/1.1\r\nHost: {name}\r\n\r\n").as_bytes())?;
    Ok(stream.read(&mut [0; 1]).is_ok_and(|length| length == 1))
}

fn mbits(bytes: u64, time: Duration) -> f64 {
    bytes as f64 * 8.0 / 1e6 / time.as_secs_f64()
}

impl Delays {
    pub fn new(mut delays: Vec<Duration>, sent: usize) -> Self {
        delays.sort();
        let percentile = |percent: usize| {
            let position = (delays.len() * percent).div_ceil(100).max(1) - 1;
            delays.get(position).map_or(f64::INFINITY, |delay| delay.as_secs_f64() * 1e3)
        };
        Self { median: percentile(50), slow: percentile(95), sent, lost: sent - delays.len() }
    }
}
