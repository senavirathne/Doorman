use std::io::{self, Read};

use socket2::{Domain, Socket, Type};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

/// Tells when this Mac gets or loses a network address. The kernel announces that on a routing socket,
/// among other news.
pub struct AddressChanges(AsyncFd<Socket>);

impl AddressChanges {
    pub fn new() -> io::Result<Self> {
        let socket = Socket::new(Domain::from(libc::PF_ROUTE), Type::RAW, None)?;
        socket.set_nonblocking(true)?;
        // SAFETY: the socket keeps its file descriptor open for as long as it lives.
        Ok(Self(unsafe { AsyncFd::register(socket)? }))
    }

    pub async fn next(&self) {
        const KIND: usize = 3; // rtm_type in struct rt_msghdr
        loop {
            let mut news = [0; 2048];
            let read = self.0.async_io(Interest::READABLE, |mut socket| socket.read(&mut news)).await;
            // An error means that some news got lost, and a change may have been among it.
            if read.is_err() || matches!(news[KIND].into(), libc::RTM_NEWADDR | libc::RTM_DELADDR) {
                return;
            }
        }
    }
}
