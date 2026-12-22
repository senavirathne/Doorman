//! Turns QUIC down, so that apps use TCP instead, where Doorman can see them.

use std::io;

use tokio::net::UdpSocket;

/// A reserved version, which nobody speaks. It is there four times because macOS drops packets with fewer
/// than 21 bytes.
const NO_REAL_VERSION: [u8; 16] = [0x0a; 16];

/// Tells every app that starts a connection that the server has none of its versions. The app then gives
/// up at once. Some would wait for half a minute if their packets were dropped, or refused by the network.
pub async fn refuse_quic(socket: UdpSocket) -> io::Result<()> {
    let mut packet = [0; 1500];
    loop {
        let (length, app) = socket.recv_from(&mut packet).await?;
        if let Some(refusal) = refusal(&packet[..length]) {
            let _ = socket.send_to(&refusal, app).await; // the app may be gone
        }
    }
}

/// A Version Negotiation packet (RFC 8999, section 6). None if the packet doesn't start a connection.
fn refusal(packet: &[u8]) -> Option<Vec<u8>> {
    let ([form, _version @ ..], rest) = packet.split_first_chunk::<5>()?;
    if form & 0x80 == 0 {
        return None;
    }
    let (server_id, rest) = split_id(rest)?;
    let (app_id, _) = split_id(rest)?;
    Some([&[0xc0, 0, 0, 0, 0], app_id, server_id, &NO_REAL_VERSION].concat())
}

/// Splits off a connection id, together with the length in front of it.
fn split_id(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    bytes.split_at_checked(1 + usize::from(*bytes.first()?))
}
