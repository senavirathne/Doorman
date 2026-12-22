//! Refuses QUIC connections, so that apps use TCP instead, where Doorman can see them.

use std::io;

use aes_gcm::Aes128Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::aes::Aes128;
use aes_gcm::aes::cipher::BlockCipherEncrypt;
use hkdf::Hkdf;
use sha2::Sha256;
use tokio::net::UdpSocket;

/// Apps start with this version, even if they know others.
const VERSION_1: [u8; 4] = [0, 0, 0, 1];

/// A CONNECTION_CLOSE frame: CONNECTION_REFUSED, because of no particular frame, and without a text.
const REFUSED: [u8; 4] = [0x1c, 2, 0, 0];

/// Anyone can work out the keys of a first packet from this and the server's id (RFC 9001, section 5.2).
const SALT: [u8; 20] = *b"\x38\x76\x2c\xf7\xf5\x59\x34\xb3\x4d\x17\x9a\xe6\xa4\xc8\x0c\xad\xcc\xbb\x7f\x0a";

/// Refuses every connection that an app starts. The app then gives up at once. Some would wait for half a
/// minute if their packets were dropped, or refused by the network.
pub async fn refuse_quic(socket: UdpSocket) -> io::Result<()> {
    let mut packet = [0; 1500];
    loop {
        let (length, app) = socket.recv_from(&mut packet).await?;
        if let Some(refusal) = refusal(&packet[..length]) {
            let _ = socket.send_to(&refusal, app).await; // the app may be gone
        }
    }
}

/// The server's first packet (RFC 9000, section 17.2.2). None if the app's packet doesn't start a connection.
fn refusal(packet: &[u8]) -> Option<Vec<u8>> {
    let ([form, version @ ..], rest) = packet.split_first_chunk::<5>()?;
    if form & 0x80 == 0 || *version != VERSION_1 {
        return None;
    }
    let (server_id, rest) = split_id(rest)?;
    let (app_id, _) = split_id(rest)?;

    const LENGTH: u8 = 1 + REFUSED.len() as u8 + 16; // the packet number, the frame and its signature
    // The ids change places. Then there is no token, the length of the rest, and packet number 0.
    let header = [[0xc0].as_slice(), version, app_id, server_id, &[0, LENGTH, 0]].concat();
    Some(encrypt(header, &REFUSED, &server_id[1..]))
}

/// Splits off a connection id, together with the length in front of it.
fn split_id(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    bytes.split_at_checked(1 + usize::from(*bytes.first()?))
}

/// Encrypts the frame, and those parts of the header that hold the packet number (RFC 9001, section 5).
fn encrypt(mut header: Vec<u8>, frame: &[u8], server_id: &[u8]) -> Vec<u8> {
    let secret: [u8; 32] = derive(&Hkdf::new(Some(&SALT), server_id), "server in");
    let secret = Hkdf::from_prk(&secret).expect("the secret is as long as a hash");
    let key: [u8; 16] = derive(&secret, "quic key");
    let nonce: [u8; 12] = derive(&secret, "quic iv");
    let header_key: [u8; 16] = derive(&secret, "quic hp");

    let frame = Payload { msg: frame, aad: &header };
    let frame = Aes128Gcm::new(&key.into()).encrypt(&nonce.into(), frame).expect("the frame is short");
    // The sample starts four bytes after the packet number does, and that has only one byte.
    let mut mask = *frame[3..].first_chunk::<16>().expect("the signature alone has 16 bytes");
    Aes128::new(&header_key.into()).encrypt_block((&mut mask).into());
    header[0] ^= mask[0] & 0x0f;
    *header.last_mut().expect("the header ends with the packet number") ^= mask[1];
    [header, frame].concat()
}

/// HKDF-Expand-Label (RFC 8446, section 7.1).
fn derive<const LENGTH: usize>(secret: &Hkdf<Sha256>, label: &str) -> [u8; LENGTH] {
    let label = format!("tls13 {label}");
    let info = [&[0, LENGTH as u8, label.len() as u8], label.as_bytes(), &[0]].concat();
    let mut key = [0; LENGTH];
    secret.expand(&info, &mut key).expect("the key is short");
    key
}
