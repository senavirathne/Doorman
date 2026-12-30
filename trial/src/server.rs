//! The servers of the test network. Port 7 sends back what it gets. The others talk HTTP: they send and take as much data
//! as anyone wants, and say which site they are.

use std::io;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

pub const ECHO: u16 = 7;
pub const WEB: u16 = 80;

/// For a network with a real line, such as one between two computers. Never ends.
pub async fn run(address: IpAddr) -> io::Result<()> {
    let (echo, web) = (TcpListener::bind((address, ECHO)).await?, TcpListener::bind((address, WEB)).await?);
    let udp = UdpSocket::bind((address, ECHO)).await?;
    tokio::try_join!(accept(echo, ECHO), accept(web, WEB), echo_packets(udp))?;
    Ok(())
}

async fn accept(listener: TcpListener, port: u16) -> io::Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(serve(stream, port));
    }
}

async fn echo_packets(socket: UdpSocket) -> io::Result<()> {
    let mut packet = [0; 2048];
    loop {
        let (length, from) = socket.recv_from(&mut packet).await?;
        socket.send_to(&packet[..length], from).await?;
    }
}

pub async fn serve(mut stream: TcpStream, port: u16) -> io::Result<()> {
    stream.set_nodelay(true)?;
    if port == ECHO {
        let mut bytes = [0; 2048];
        loop {
            match stream.read(&mut bytes).await? {
                0 => return Ok(()),
                length => stream.write_all(&bytes[..length]).await?,
            }
        }
    }
    let mut request = Vec::new();
    let body = loop {
        if stream.read_buf(&mut request).await? == 0 {
            return Ok(());
        }
        if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            break request.split_off(end + 4);
        }
    };
    let request = String::from_utf8_lossy(&request).into_owned();
    let field = |name: &str| {
        let line = request.lines().find_map(|line| line.split_once(':').filter(|it| it.0.eq_ignore_ascii_case(name)));
        line.map(|(_, value)| value.trim())
    };
    match request.split(' ').nth(1).unwrap_or_default().split_at_checked("/download".len()) {
        Some(("/download", bytes)) => send(&mut stream, bytes.trim_start_matches('/').parse().ok()).await,
        // Takes nothing more, as if its disk were too slow.
        _ if request.starts_with("POST /stall") => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Ok(())
        }
        _ if ["POST", "PUT", "UPLOAD"].iter().any(|start| request.starts_with(start)) => {
            if field("Expect").is_some() {
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
            }
            let length = field("Content-Length").and_then(|length| length.parse().ok());
            let report = take(&mut stream, body.len() as u64, length).await?;
            answer(&mut stream, &report).await
        }
        _ => answer(&mut stream, &format!("This is {}.", field("Host").unwrap_or("a server"))).await,
    }
}

async fn answer(stream: &mut TcpStream, text: &str) -> io::Result<()> {
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
    stream.write_all(format!("{head}{text}").as_bytes()).await?;
    stream.shutdown().await
}

/// So many bytes, or as many as the other side takes.
async fn send(stream: &mut TcpStream, bytes: Option<u64>) -> io::Result<()> {
    let length = bytes.map_or(String::new(), |bytes| format!("Content-Length: {bytes}\r\n"));
    stream.write_all(format!("HTTP/1.1 200 OK\r\n{length}Connection: close\r\n\r\n").as_bytes()).await?;
    let block = vec![b'x'; 256 << 10];
    let mut left = bytes.unwrap_or(u64::MAX);
    while left > 0 {
        let part = left.min(block.len() as u64);
        stream.write_all(&block[..part as usize]).await?;
        left -= part;
    }
    stream.shutdown().await
}

/// Takes so many bytes, or all until the end. Says how many there were, and how long it took from the first to the last.
async fn take(stream: &mut TcpStream, before: u64, length: Option<u64>) -> io::Result<String> {
    let mut block = vec![0; 256 << 10];
    let (mut taken, start) = (before, Instant::now());
    let mut end = start;
    while length.is_none_or(|length| taken < length) {
        match stream.read(&mut block).await? {
            0 => break,
            part => taken += part as u64,
        }
        end = Instant::now();
    }
    Ok(format!("{taken} bytes in {} µs", (end - start).as_micros()))
}
