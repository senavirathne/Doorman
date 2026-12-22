//! Turning QUIC down, over real sockets on this machine.

use std::net::Ipv4Addr;
use std::time::Duration;

use doorman::refuse_quic;
use tokio::net::UdpSocket;
use tokio::time::timeout;

/// The start of an app's first packet: version 1, the server's connection id and the app's own.
const HELLO: &[u8] = b"\xc3\x00\x00\x00\x01\x08serverid\x05appid, and the encrypted rest";
const NO_REAL_VERSION: [u8; 16] = [0x0a; 16];

/// An app's socket, connected to one where QUIC is refused.
async fn app() -> UdpSocket {
    let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let app = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    app.connect(server.local_addr().unwrap()).await.unwrap();
    tokio::spawn(refuse_quic(server));
    app
}

async fn next_answer(app: &UdpSocket) -> Vec<u8> {
    let mut answer = vec![0; 1500];
    let length = timeout(Duration::from_secs(5), app.recv(&mut answer)).await.unwrap().unwrap();
    answer.truncate(length);
    answer
}

/// The app only accepts an answer that has its ids, each at the other one's place.
#[tokio::test]
async fn offers_only_a_version_that_nobody_speaks() {
    let app = app().await;
    app.send(HELLO).await.unwrap();
    let expected = [b"\xc0\x00\x00\x00\x00\x05appid\x08serverid", &NO_REAL_VERSION[..]].concat();
    assert_eq!(next_answer(&app).await, expected);
}

/// macOS drops QUIC packets with fewer than 21 bytes.
#[tokio::test]
async fn the_shortest_answer_is_long_enough_for_macos() {
    let app = app().await;
    app.send(b"\xc0\x00\x00\x00\x01\x00\x00").await.unwrap(); // without ids
    assert!(next_answer(&app).await.len() >= 21);
}

#[tokio::test]
async fn answers_only_the_start_of_a_connection() {
    let app = app().await;
    let later_quic_packet = b"\x43serverid, and the encrypted rest".as_slice();
    let wireguard = b"\x01\x00\x00\x00 and its keys".as_slice();
    for packet in [b"".as_slice(), b"\xc3\x00\x00", &HELLO[..10], later_quic_packet, wireguard] {
        app.send(packet).await.unwrap();
    }
    app.send(b"\xc0\x00\x00\x00\x01\x00\x03end").await.unwrap();
    assert!(next_answer(&app).await.starts_with(b"\xc0\x00\x00\x00\x00\x03end\x00"));
}
