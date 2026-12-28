//! Compares ways to open a connection, because one of them loses a tick of Windows' clock.

use std::io;
use std::net::{SocketAddr, TcpStream as BlockingStream};
use std::time::{Duration, Instant};

use tokio::net::{TcpSocket, TcpStream};
use tokio::runtime::Runtime;
use tokio::task::spawn_blocking;

use super::network;
use super::ways::Ways;
use crate::measure::Delays;

pub fn compare(server: SocketAddr, count: usize) -> io::Result<()> {
    let ways = Ways::new_without_adapter()?;
    let way = ways.to(server.ip()).ok_or(io::ErrorKind::NetworkUnreachable)?;
    let runtime = Runtime::new()?;
    let mut results = [const { Vec::new() }; 5];
    for _ in 0..count {
        let start = Instant::now();
        drop(BlockingStream::connect(server)?);
        results[0].push(start.elapsed());

        results[1].push(runtime.block_on(async {
            let start = Instant::now();
            TcpStream::connect(server).await.map(|_| start.elapsed())
        })?);

        let on_a_worker = async move {
            let start = Instant::now();
            TcpStream::connect(server).await.map(|_| start.elapsed())
        };
        results[2].push(runtime.block_on(runtime.spawn(on_a_worker)).expect("it doesn't panic")?);

        let with_an_interface = async move {
            let start = Instant::now();
            let socket = if server.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
            network::use_interface(&socket, server.is_ipv4(), way)?;
            socket.connect(server).await.map(|_| start.elapsed())
        };
        results[3].push(runtime.block_on(runtime.spawn(with_an_interface)).expect("it doesn't panic")?);

        let blocking = async move {
            let start = Instant::now();
            spawn_blocking(move || network::connect(server, way)).await.expect("it doesn't panic")?;
            io::Result::Ok(start.elapsed())
        };
        results[4].push(runtime.block_on(runtime.spawn(blocking)).expect("it doesn't panic")?);
        std::thread::sleep(Duration::from_millis(3));
    }
    let names =
        ["blocking", "tokio", "tokio, on a worker", "tokio, with an interface", "blocking, on a thread of tokio"];
    for (name, delays) in names.into_iter().zip(results) {
        let delays = Delays::new(delays, count);
        println!("{name}: median {:.2} ms, 95 % within {:.2} ms", delays.percentile(50), delays.percentile(95));
    }
    Ok(())
}
