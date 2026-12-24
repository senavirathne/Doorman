//! Tries TLS through macOS's Network framework.

mod tls;

use std::io;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn page(host: &str, path: &str) -> io::Result<Vec<u8>> {
    let mut server = tls::connect(host, 443, host).await?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    server.write_all(request.as_bytes()).await?;
    let mut answer = Vec::new();
    server.read_to_end(&mut answer).await?;
    Ok(answer)
}

#[tokio::main]
async fn main() {
    let answer = page("example.com", "/").await.unwrap();
    println!("example.com: {} bytes, {:?}", answer.len(), String::from_utf8_lossy(&answer[..60]));
    let large = page("static.rust-lang.org", "/dist/channel-rust-1.90.0.toml").await.unwrap();
    let text = String::from_utf8_lossy(&large);
    let length = text.lines().find(|line| line.to_lowercase().starts_with("content-length")).unwrap_or("?");
    println!("a large file: {length}, {} bytes with the header", large.len());
    let start = std::time::Instant::now();
    let pages = (0..20).map(|_| tokio::spawn(page("example.com", "/")));
    let mut good = 0;
    for page in pages.collect::<Vec<_>>() {
        good += usize::from(page.await.unwrap().is_ok_and(|page| page.len() == answer.len()));
    }
    println!("{good} of 20 at the same time, in {:?}", start.elapsed());
    for host in ["expired.badssl.com", "wrong.host.badssl.com", "self-signed.badssl.com", "nobody.invalid"] {
        println!("{host}: {:?}", tls::connect(host, 443, host).await.map(drop));
    }
    println!("another name: {:?}", tls::connect("example.com", 443, "www.apple.com").await.map(drop));
    println!("no TLS there: {:?}", tls::connect("example.com", 80, "example.com").await.map(drop));
    println!("refused: {:?}", tls::connect("127.0.0.1", 9, "localhost").await.map(drop));
}
