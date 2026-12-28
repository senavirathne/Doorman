//! Measures a network the way that apps feel it.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use socket2::SockRef;

use crate::server::{ECHO, WEB};

const CONNECTIONS: usize = 4;
/// A web page opens many connections at once.
const CONNECTIONS_OF_A_PAGE: usize = 50;
/// Each connection needs a moment until it is as fast as the line.
const RUN_UP: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(2);

pub struct Measurement {
    /// In Mbit/s.
    pub download: f64,
    pub upload: f64,
    pub idle: Delays,
    pub under_load: Delays,
    /// Until a new connection is open.
    pub connecting: Delays,
    /// Until it has its first answer.
    pub new_connections: Delays,
    /// Until each of the new connections has its first answer.
    pub page: Delays,
}

/// Takes about four times as long.
pub fn measure(server: IpAddr, time: Duration) -> io::Result<Measurement> {
    let idle = echo(server, time)?;
    let [connecting, new_connections] = connect(server, 100)?;
    let download = download(server, time, || Ok(()))?.0;
    let under_load = self::download(server, time, || echo(server, time - RUN_UP))?.1;
    let upload = upload(server, time)?;
    let page = pages(server, 20)?;
    Ok(Measurement { download, upload, idle, under_load, connecting, new_connections, page })
}

/// Lets something else happen as soon as the line is full. Returns the speed, too.
fn download<T>(server: IpAddr, time: Duration, meanwhile: impl FnOnce() -> io::Result<T>) -> io::Result<(f64, T)> {
    let (is_over, received) = (AtomicBool::new(false), AtomicU64::new(0));
    thread::scope(|scope| {
        let connection = || -> io::Result<()> {
            let mut stream = TcpStream::connect((server, WEB))?;
            stream.set_read_timeout(Some(LONGEST))?;
            stream.write_all(b"GET /download HTTP/1.1\r\nHost: download.example\r\n\r\n")?;
            let mut block = vec![0; 256 << 10];
            while !is_over.load(Ordering::Relaxed) {
                received.fetch_add(stream.read(&mut block)? as u64, Ordering::Relaxed);
            }
            Ok(())
        };
        let connections: Vec<_> = (0..CONNECTIONS).map(|_| scope.spawn(connection)).collect();
        thread::sleep(RUN_UP);
        let (start, before) = (Instant::now(), received.load(Ordering::Relaxed));
        let result = meanwhile();
        thread::sleep((time - RUN_UP).saturating_sub(start.elapsed()));
        let speed = mbits(received.load(Ordering::Relaxed) - before, start.elapsed());
        is_over.store(true, Ordering::Relaxed);
        for connection in connections {
            connection.join().expect("no part of this panics")?;
        }
        Ok((speed, result?))
    })
}

/// The server says how fast the data has come. Here, it would only be on its way.
fn upload(server: IpAddr, time: Duration) -> io::Result<f64> {
    let connection = || -> io::Result<f64> {
        let mut stream = TcpStream::connect((server, WEB))?;
        SockRef::from(&stream).set_send_buffer_size(4 << 20)?; // else this would be what limits the speed
        stream.write_all(b"POST /upload HTTP/1.1\r\nHost: upload.example\r\n\r\n")?;
        let (block, start) = (vec![b'x'; 256 << 10], Instant::now());
        while start.elapsed() < time {
            stream.write_all(&block)?;
        }
        stream.shutdown(Shutdown::Write)?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        let report = answer.rsplit("\r\n").next().unwrap_or_default();
        let mut numbers = report.split(' ').filter_map(|word| word.parse::<u64>().ok());
        match (numbers.next(), numbers.next()) {
            (Some(bytes), Some(micros)) => Ok(mbits(bytes, Duration::from_micros(micros))),
            _ => Err(io::Error::other(format!("the server has answered “{report}”"))),
        }
    };
    thread::scope(|scope| {
        let connections: Vec<_> = (0..CONNECTIONS).map(|_| scope.spawn(connection)).collect();
        connections.into_iter().map(|connection| connection.join().expect("no part of this panics")).sum()
    })
}

/// Small packets, as in a call or a game: a hundred each second.
fn echo(server: IpAddr, time: Duration) -> io::Result<Delays> {
    const PAUSE: Duration = Duration::from_millis(10);
    let any: IpAddr = if server.is_ipv4() { [0u8; 4].into() } else { [0u16; 8].into() };
    let socket = UdpSocket::bind((any, 0))?;
    socket.connect((server, ECHO))?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let count = (time.as_millis() / PAUSE.as_millis()) as u32;
    let start = Instant::now();
    thread::scope(|scope| {
        let sending = scope.spawn(|| -> io::Result<()> {
            for number in 0..count {
                thread::sleep((PAUSE * number).saturating_sub(start.elapsed()));
                let mut packet = [0; 160];
                packet[..8].copy_from_slice(&(start.elapsed().as_nanos() as u64).to_be_bytes());
                socket.send(&packet)?;
            }
            Ok(())
        });
        let mut delays = Vec::new();
        let mut packet = [0; 2048];
        while delays.len() < count as usize {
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
        Ok(Delays::new(delays, count as usize))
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

/// How long the answers took.
pub struct Delays {
    sorted: Vec<Duration>,
    expected: usize,
}

impl Delays {
    pub fn new(mut delays: Vec<Duration>, expected: usize) -> Self {
        delays.sort();
        Self { sorted: delays, expected }
    }

    /// So many percent were at least as fast. In milliseconds.
    pub fn percentile(&self, percent: usize) -> f64 {
        let position = (self.sorted.len() * percent).div_ceil(100).max(1) - 1;
        self.sorted.get(position).map_or(f64::NAN, |delay| delay.as_secs_f64() * 1e3)
    }

    /// In percent.
    pub fn lost(&self) -> f64 {
        (self.expected - self.sorted.len()) as f64 * 100.0 / self.expected as f64
    }
}

/// JSON, for the scripts.
impl fmt::Display for Measurement {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, r#"{{"download":{:.1},"upload":{:.1}"#, self.download, self.upload)?;
        for (name, delays) in [
            ("idle", &self.idle),
            ("under_load", &self.under_load),
            ("connecting", &self.connecting),
            ("new_connections", &self.new_connections),
            ("page", &self.page),
        ] {
            let (median, slow, lost) = (delays.percentile(50), delays.percentile(95), delays.lost());
            write!(formatter, r#","{name}":{median:.3},"{name}_95":{slow:.3},"{name}_lost":{lost:.2}"#)?;
        }
        write!(formatter, "}}")
    }
}
