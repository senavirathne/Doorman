//! Compares ways to wait for an answer from the network: a thread that sleeps until it comes, and tokio.

use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream as BlockingStream};
use std::thread;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

use crate::measure::Delays;
use crate::server::ECHO;

/// Prints how long the answers of the echo server take, for each way.
pub fn compare(server: IpAddr, count: usize) -> io::Result<()> {
    const PAUSE: Duration = Duration::from_millis(3);
    let runtime = Runtime::new()?;
    let mut blocking = BlockingStream::connect((server, ECHO))?;
    blocking.set_nodelay(true)?;
    let mut with_tokio = runtime.block_on(TcpStream::connect((server, ECHO)))?;
    with_tokio.set_nodelay(true)?;

    let mut delays = [Vec::new(), Vec::new()];
    for _ in 0..count {
        let start = Instant::now();
        blocking.write_all(b"?")?;
        blocking.read_exact(&mut [0; 1])?;
        delays[0].push(start.elapsed());
        thread::sleep(PAUSE);

        let asking = async move {
            let start = Instant::now();
            with_tokio.write_all(b"?").await?;
            with_tokio.read_exact(&mut [0; 1]).await?;
            io::Result::Ok((with_tokio, start.elapsed()))
        };
        let (stream, delay) = runtime.block_on(runtime.spawn(asking)).expect("no part of this panics")?;
        with_tokio = stream;
        delays[1].push(delay);
        thread::sleep(PAUSE);
    }
    for (name, delays) in ["a thread that waits", "tokio"].into_iter().zip(delays) {
        let delays = Delays::new(delays, count);
        println!("{name}: median {:.2} ms, 95 % within {:.2} ms", delays.percentile(50), delays.percentile(95));
    }
    Ok(())
}
