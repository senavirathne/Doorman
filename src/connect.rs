//! Connects to a server for an app. macOS tells an app that it is connected as soon as its connection has come to
//! Doorman. So the app can't notice that an address doesn't answer, and try another one of the same host, as browsers do
//! and many other apps. Doorman does that for it.

use std::future::Future;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use tokio::net::{TcpSocket, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;

/// Each address has so much time for itself before the next one gets a chance too. Browsers wait about as long.
const HEAD_START: Duration = Duration::from_millis(400);
/// Then the app hears that nothing answers. macOS would try for 75 seconds.
const PATIENCE: Duration = Duration::from_secs(20);

/// Uses the first address, unless it fails or takes long. Then the others get a chance too, and what answers first counts.
/// Nobody has to find them before that. The function tries one of them.
pub(crate) async fn connect<Attempt>(
    first: SocketAddr,
    others: impl Future<Output = Vec<SocketAddr>>,
    attempt: impl Fn(SocketAddr) -> Attempt,
) -> io::Result<TcpStream>
where
    Attempt: Future<Output = io::Result<TcpStream>> + Send + 'static,
{
    let direct = attempt(first);
    tokio::pin!(direct);
    let failure = match timeout(HEAD_START, &mut direct).await {
        Ok(Ok(server)) => return Ok(server),
        Ok(Err(error)) => Some(error),
        Err(_) => None, // it goes on trying
    };
    let others = async { first_that_works(others.await.into_iter().map(attempt)).await };
    let server = timeout(PATIENCE, async {
        tokio::select! {
            Ok(server) = &mut direct, if failure.is_none() => Some(server),
            Ok(server) = others => Some(server),
            else => None,
        }
    });
    let server = server.await.ok().flatten();
    server.ok_or_else(|| failure.unwrap_or_else(|| ErrorKind::TimedOut.into()))
}

/// Waits until the other side says something, and leaves that to be read. False if it leaves without a word.
pub(crate) async fn speaks(stream: &TcpStream) -> io::Result<bool> {
    stream.peek(&mut [0]).await.map(|length| length > 0)
}

/// Begins one attempt after the other, and returns what works first. An error is the one of the last that has failed.
pub(crate) async fn first_that_works<T, Attempt>(attempts: impl IntoIterator<Item = Attempt>) -> io::Result<T>
where
    T: Send + 'static,
    Attempt: Future<Output = io::Result<T>> + Send + 'static,
{
    let (mut attempts, mut running) = (attempts.into_iter(), JoinSet::new());
    let mut failure = io::Error::from(ErrorKind::NotFound);
    loop {
        let next = attempts.next();
        let patience = if next.is_some() { HEAD_START } else { Duration::MAX };
        if let Some(attempt) = next {
            running.spawn(attempt);
        }
        match timeout(patience, running.join_next()).await {
            Ok(Some(Ok(Ok(result)))) => return Ok(result),
            Ok(Some(Ok(Err(error)))) => failure = error,
            Ok(None) => return Err(failure),
            _ => {} // it goes on trying
        }
    }
}

/// Connects from one of this computer's own addresses, or from the usual one. It decides through which network the data goes,
/// such as a VPN.
pub async fn connect_from(from: Option<IpAddr>, to: SocketAddr) -> io::Result<TcpStream> {
    let socket = if to.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
    if let Some(from) = from {
        socket.bind(SocketAddr::new(from, 0))?;
    }
    socket.connect(to).await
}

/// The own address that this computer uses for a server. This sends nothing.
pub fn usual_source(to: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = if to.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect(to).ok()?;
    Some(socket.local_addr().ok()?.ip())
}
