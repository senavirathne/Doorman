//! Refusing QUIC, over real sockets on this machine.

use std::net::Ipv4Addr;
use std::time::Duration;

use aes_gcm::Aes128Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::aes::Aes128;
use aes_gcm::aes::cipher::BlockCipherEncrypt;
use doorman::refuse_quic;
use tokio::net::UdpSocket;
use tokio::time::timeout;

/// The start of an app's first packet: version 1, the server's connection id and the app's own.
const HELLO: &[u8] = b"\xc3\x00\x00\x00\x01\x08\x83\x94\xc8\xf0\x3e\x51\x57\x08\x05appid, and the encrypted rest";

// The keys of a server with that id, from RFC 9001, appendix A.1.
const KEY: u128 = 0xcf3a5331653c364c88f0f379b6067e37;
const NONCE: [u8; 12] = [0x0a, 0xc1, 0x49, 0x3c, 0xa1, 0x90, 0x58, 0x53, 0xb0, 0xbb, 0xa0, 0x3e];
const HEADER_KEY: u128 = 0xc206b8d9b9f0f37644430b490eeaa314;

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

#[tokio::test]
async fn refuses_the_connection_with_the_servers_keys() {
    let app = app().await;
    app.send(HELLO).await.unwrap();
    let answer = next_answer(&app).await;

    let (header, rest) = answer.split_at(answer.len() - 20);
    let mut header = header.to_vec();
    let mut mask = rest[3..19].try_into().unwrap();
    Aes128::new(&HEADER_KEY.to_be_bytes().into()).encrypt_block(&mut mask);
    header[0] ^= mask[0] & 0x0f;
    *header.last_mut().unwrap() ^= mask[1];
    let rest = Payload { msg: rest, aad: &header };
    let frame = Aes128Gcm::new(&KEY.to_be_bytes().into()).decrypt(&NONCE.into(), rest).unwrap();

    // Version 1, from the server's id to the app's. No token, 21 more bytes, packet number 0.
    assert_eq!(header, b"\xc0\x00\x00\x00\x01\x05appid\x08\x83\x94\xc8\xf0\x3e\x51\x57\x08\x00\x15\x00");
    assert_eq!(frame, b"\x1c\x02\x00\x00"); // CONNECTION_CLOSE with CONNECTION_REFUSED
}

#[tokio::test]
async fn answers_only_the_start_of_a_connection() {
    let app = app().await;
    let later_quic_packet = b"\x43serverid, and the encrypted rest".as_slice();
    let another_version = b"\xc3\x00\x00\x00\x02\x00\x05appid, and more".as_slice();
    let wireguard = b"\x01\x00\x00\x00 and its keys".as_slice();
    for packet in [b"".as_slice(), b"\xc3\x00\x00", &HELLO[..10], later_quic_packet, another_version, wireguard] {
        app.send(packet).await.unwrap();
    }
    app.send(b"\xc0\x00\x00\x00\x01\x00\x03end").await.unwrap();
    assert!(next_answer(&app).await[1..].starts_with(b"\x00\x00\x00\x01\x03end"));
}
