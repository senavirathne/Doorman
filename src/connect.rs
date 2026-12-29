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

/// A way to a server.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Route {
    /// This computer's own address. It decides through which network the data goes, such as a VPN.
    pub(crate) from: IpAddr,
    pub(crate) to: SocketAddr,
}

impl Route {
    async fn connect(self) -> io::Result<TcpStream> {
        let socket = if self.to.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
        socket.bind(SocketAddr::new(self.from, 0))?;
        socket.connect(self.to).await
    }
}

/// Uses the first route, unless it fails or takes long. Then the others get a chance too, and what answers first counts.
/// Nobody has to find them before that.
pub(crate) async fn connect(first: Route, others: impl Future<Output = Vec<Route>>) -> io::Result<TcpStream> {
    let direct = first.connect();
    tokio::pin!(direct);
    let failure = match timeout(HEAD_START, &mut direct).await {
        Ok(Ok(server)) => return Ok(server),
        Ok(Err(error)) => Some(error),
        Err(_) => None, // it goes on trying
    };
    let server = timeout(PATIENCE, async {
        tokio::select! {
            Ok(server) = &mut direct, if failure.is_none() => Some(server),
            Some(server) = first_that_answers(others) => Some(server),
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

async fn first_that_answers(routes: impl Future<Output = Vec<Route>>) -> Option<TcpStream> {
    let mut attempts = JoinSet::new();
    for route in routes.await {
        attempts.spawn(route.connect());
        if let Ok(Some(Ok(Ok(server)))) = timeout(HEAD_START, attempts.join_next()).await {
            return Some(server);
        }
    }
    while let Some(attempt) = attempts.join_next().await {
        if let Ok(Ok(server)) = attempt {
            return Some(server);
        }
    }
    None
}

/// The own address that this computer uses for a server. This sends nothing.
pub fn usual_source(to: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = if to.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect(to).ok()?;
    Some(socket.local_addr().ok()?.ip())
}
