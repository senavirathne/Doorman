//! The addresses of proxies, and how to talk to them. The servers here are written from the protocols' descriptions.

mod private;

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use doorman::{Connection, Hostname, Proxies, Proxy, ProxyName, ProxyPlace, ProxyRule, Rules, ServerStream, Target};
use private::{ONLY_THE_OWNER, readers};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, copy_bidirectional, duplex};
use tokio::net::{TcpListener, TcpStream};

const ID: &str = "d342d11e-d424-4583-b36e-524ab1f0afa4";
const NO_ID: &str = "That isn’t a user ID, such as d342d11e-d424-4583-b36e-524ab1f0afa4.";

fn proxy(address: &str) -> Proxy {
    address.parse().unwrap_or_else(|problem| panic!("{address}: {problem}"))
}

#[test]
fn a_proxy_has_an_address() {
    for (typed, shown) in [
        ("socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080"),
        ("socks5h://Proxy.Example.com", "socks5://proxy.example.com:1080"),
        ("http://proxy.example.com:8080/", "http://proxy.example.com:8080"),
        ("HTTP://proxy.example.com", "http://proxy.example.com:80"),
        ("https://proxy.example.com", "https://proxy.example.com:443"),
        ("https://[2001:db8::1]:8443", "https://[2001:db8::1]:8443"),
        ("socks5://me@10.0.0.1", "socks5://me@10.0.0.1:1080"),
        (&format!("vless://{ID}@example.com"), "vless://example.com:443"),
        (&format!("vless://{ID}@example.com:8443?type=tcp&security=tls&encryption=none"), "vless://example.com:8443"),
        (
            &format!("vless://{ID}@1.2.3.4:443?type=ws&path=%2Fchat&host=a.example&sni=b.example#Home"),
            "vless://1.2.3.4:443?type=ws",
        ),
        (&format!("vless://{ID}@example.com#@my_channel"), "vless://example.com:443"),
    ] {
        assert_eq!(proxy(typed).to_string(), shown, "{typed}");
        assert_eq!(proxy(&proxy(typed).with_secrets()), proxy(typed), "the file has everything: {typed}");
    }
}

#[test]
fn nothing_shows_a_secret() {
    for (address, secrets) in [
        ("https://me:s%3Acr%40t+1@proxy.example.com", &["s:cr@t+1", "s%3Acr"][..]),
        (&format!("vless://{ID}@example.com?type=ws&path=%2Fhidden"), &[ID, "d342d11e", "hidden"]),
    ] {
        let proxy = proxy(address);
        let shown = format!("{proxy} {proxy:?}");
        assert!(secrets.iter().all(|secret| !shown.contains(secret)), "{shown}");
        assert_eq!(self::proxy(&proxy.with_secrets()), proxy);
        assert_eq!(proxy.missing_secret(), None);
    }
}

/// Then nobody has to type it where others can see it.
#[test]
fn a_secret_can_come_later() {
    let mut socks = proxy("socks5://me@127.0.0.1");
    assert_eq!(socks.missing_secret(), Some("password"));
    socks.add_secret("a:b@c/d?e#f %").unwrap();
    assert_eq!((socks.missing_secret(), socks.to_string()), (None, "socks5://me@127.0.0.1:1080".to_string()));
    assert_eq!(proxy(&socks.with_secrets()), socks);

    let mut vless = proxy("vless://example.com?type=ws&path=/chat");
    assert_eq!(vless.missing_secret(), Some("user ID"));
    assert_eq!(vless.add_secret("not an ID").unwrap_err(), NO_ID, "it can be almost the right one");
    vless.add_secret(ID).unwrap();
    assert_eq!(vless, proxy(&format!("vless://{ID}@example.com?type=ws&path=/chat")));
    assert_eq!(proxy("socks5://127.0.0.1").missing_secret(), None);
}

/// Only a percent sign with two digits stands for another letter.
#[test]
fn a_password_can_have_a_percent_sign() {
    for (typed, written) in [("%41%2b", "A%2B"), ("100%+5", "100%25%2B5"), ("5%", "5%25"), ("%zz", "%25zz")] {
        let address = proxy(&format!("socks5://me:{typed}@10.0.0.1")).with_secrets();
        assert_eq!(address, format!("socks5://me:{written}@10.0.0.1:1080"));
    }
    assert_eq!(format!("vless://+{}@example.com", &ID[1..]).parse::<Proxy>().unwrap_err(), NO_ID);
}

#[test]
fn says_what_is_wrong_with_an_address() {
    const KINDS: &str = "It starts with socks5://, http://, https:// or vless://.";
    const PORT: &str = "The port is a number from 1 to 65535, such as in 127.0.0.1:1080.";
    const TYPE_IT_LATER: &str = "The password has # or ? in it. Leave it out here, and Doorman asks for it.";
    for (address, problem) in [
        ("127.0.0.1:1080", KINDS),
        ("vmess://example.com", KINDS),
        ("socks5://", "It needs a host, such as 127.0.0.1 or proxy.example.com."),
        ("socks5://two words", "It needs a host, such as 127.0.0.1 or proxy.example.com."),
        ("socks5://127.0.0.1:99999", PORT),
        ("socks5://127.0.0.1:0", PORT),
        ("socks5://[::1]1080", PORT),
        ("socks5://me:se#cret@10.0.0.1", TYPE_IT_LATER),
        ("http://me:12?cret@10.0.0.1", TYPE_IT_LATER),
        ("vless://nobody@example.com", NO_ID),
        ("vless://example.com?security=reality", "Doorman only knows VLESS over TLS, not with security=reality."),
        ("vless://example.com?security=none", "Doorman only knows VLESS over TLS, not with security=none."),
        ("vless://example.com?type=kcp", "Doorman only knows type=tcp and type=ws, not type=kcp."),
        ("vless://example.com?flow=xtls-rprx-vision", "Doorman doesn’t know flow=xtls-rprx-vision."),
        (
            "vless://example.com?allowInsecure=1",
            "Doorman always checks the certificate, so allowInsecure can’t be used.",
        ),
    ] {
        assert_eq!(address.parse::<Proxy>().unwrap_err(), problem, "{address}");
    }
}

/// A proxy on this machine that connects to nowhere. It greets, because in some protocols the server speaks first, and then
/// sends everything back.
struct FakeProxy {
    port: u16,
    /// What it was asked for.
    asked: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Socks5,
    Http,
    Vless,
    VlessOverWebSocket,
}

impl FakeProxy {
    async fn new(kind: Kind) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, asked) = (listener.local_addr().unwrap().port(), Arc::<Mutex<Vec<String>>>::default());
        let notes = asked.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(answer(kind, stream, notes.clone()));
            }
        });
        Self { port, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().drain(..).collect()
    }
}

async fn answer(kind: Kind, mut stream: TcpStream, asked: Arc<Mutex<Vec<String>>>) -> io::Result<()> {
    let note = |text: String| asked.lock().unwrap().push(text);
    match kind {
        Kind::Socks5 => {
            let [5, count] = read(&mut stream).await? else { return Ok(()) };
            let mut methods = vec![0; count.into()];
            stream.read_exact(&mut methods).await?;
            if methods.contains(&2) {
                stream.write_all(&[5, 2]).await?;
                let [1, length] = read(&mut stream).await? else { return Ok(()) };
                let name = text(&mut stream, length).await?;
                let [length] = read(&mut stream).await?;
                let password = text(&mut stream, length).await?;
                note(format!("{name} {password}"));
                stream.write_all(&[1, u8::from(password != "s:cret")]).await?;
            } else {
                stream.write_all(&[5, 0]).await?;
            }
            let [5, 1, 0, kind] = read(&mut stream).await? else { return Ok(()) };
            let target = target(&mut stream, kind, [1, 3, 4]).await?;
            note(target.clone());
            if target.starts_with("nobody.example") {
                return stream.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            }
            stream.write_all(&[&[5, 0, 0, 3, 5][..], b"proxy", &[0, 80]].concat()).await?;
            echo(stream).await
        }
        Kind::Http => {
            let header = header(&mut stream).await?;
            let mut lines = header.lines();
            note(lines.next().unwrap().to_string());
            let authorization = lines.find(|line| line.starts_with("Proxy-Authorization"));
            if header.contains("refused.example") {
                return stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 2\r\n\r\nno").await;
            }
            if header.contains("private.example") && authorization != Some("Proxy-Authorization: Basic bWU6czpjcmV0") {
                return stream.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").await;
            }
            stream.write_all(b"HTTP/1.1 200 Connection established\r\nVia: 1.1 proxy\r\n\r\n").await?;
            echo(stream).await
        }
        Kind::Vless => vless(stream, asked).await,
        Kind::VlessOverWebSocket => {
            let header = header(&mut stream).await?;
            note(header.lines().next().unwrap().to_string());
            let line = |name: &str| header.lines().find_map(|line| line.strip_prefix(name)).unwrap_or_default();
            note(line("Host: ").to_string());
            assert!(line("Upgrade: ") == "websocket" && line("Connection: ") == "Upgrade", "{header}");
            assert_eq!(line("Sec-WebSocket-Version: "), "13");
            let accept = Sha1::digest(line("Sec-WebSocket-Key: ").to_string() + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
            let accept = String::from_utf8(run("base64", &accept)).unwrap();
            let answer = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade";
            stream.write_all(format!("{answer}\r\nSec-WebSocket-Accept: {}\r\n\r\n", accept.trim()).as_bytes()).await?;
            let (ours, theirs) = duplex(1_000);
            let (served, framed) = tokio::join!(vless(ours, asked.clone()), frames(stream, theirs, asked));
            served.and(framed)
        }
    }
}

/// The server's part of VLESS. Its answer starts with a header that can have something to skip.
async fn vless(mut stream: impl AsyncRead + AsyncWrite + Unpin, asked: Arc<Mutex<Vec<String>>>) -> io::Result<()> {
    let [version] = read(&mut stream).await?;
    let id: [u8; 16] = read(&mut stream).await?;
    let id: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    let [0, 1, high, low] = read(&mut stream).await? else { return Ok(()) };
    let [kind] = read(&mut stream).await?;
    let host = host(&mut stream, kind, [1, 2, 3]).await?;
    asked.lock().unwrap().push(format!("{version} {id} {host}:{}", u16::from_be_bytes([high, low])));
    stream.write_all(&[0, 3, 7, 7, 7]).await?;
    echo(stream).await
}

/// The server's part of a WebSocket: splits what it sends into small and large pieces, with a ping in between.
async fn frames(mut stream: TcpStream, mut inner: DuplexStream, asked: Arc<Mutex<Vec<String>>>) -> io::Result<()> {
    let (mut from, mut to) = stream.split();
    let (mut from_inner, mut to_inner) = tokio::io::split(&mut inner);
    let receiving = async {
        loop {
            let [first, second] = read(&mut from).await?;
            assert_eq!(second & 0x80, 0x80, "a client hides its data");
            let length = match second & 0x7f {
                126 => u16::from_be_bytes(read(&mut from).await?).into(),
                127 => u64::from_be_bytes(read(&mut from).await?) as usize,
                length => length.into(),
            };
            let mask: [u8; 4] = read(&mut from).await?;
            let mut data = vec![0; length];
            from.read_exact(&mut data).await?;
            data.iter_mut().zip(mask.iter().cycle()).for_each(|(byte, mask)| *byte ^= mask);
            match first {
                0x82 => to_inner.write_all(&data).await?,
                0x8a => asked.lock().unwrap().push(format!("pong {}", String::from_utf8_lossy(&data))),
                0x88 => return to_inner.shutdown().await,
                other => panic!("another kind of frame: {other:x}"),
            }
        }
    };
    let sending = async {
        let mut data = vec![0; 100_000];
        let mut is_first = true;
        loop {
            let length = from_inner.read(&mut data).await?;
            if length == 0 {
                return to.write_all(&[0x88, 0]).await;
            }
            if is_first {
                to.write_all(&[0x89, 2, b'h', b'i']).await?;
                is_first = false;
            }
            let (one, two) = data[..length].split_at(length / 2);
            to.write_all(&[&[0x02, 126][..], &(one.len() as u16).to_be_bytes(), one].concat()).await?;
            to.write_all(&[&[0x80, 127][..], &(two.len() as u64).to_be_bytes(), two].concat()).await?;
        }
    };
    tokio::select! { result = receiving => result, result = sending => result }
}

async fn echo(mut stream: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
    stream.write_all(b"220 hello\r\n").await?;
    let (mut from, mut to) = tokio::io::split(&mut stream);
    tokio::io::copy(&mut from, &mut to).await?;
    to.shutdown().await
}

async fn read<const LENGTH: usize>(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}

async fn text(stream: &mut (impl AsyncRead + Unpin), length: u8) -> io::Result<String> {
    let mut bytes = vec![0; length.into()];
    stream.read_exact(&mut bytes).await?;
    Ok(String::from_utf8(bytes).unwrap())
}

/// The protocols have other numbers for an IPv4 address, a name and an IPv6 address.
async fn host(stream: &mut (impl AsyncRead + Unpin), kind: u8, [v4, name, v6]: [u8; 3]) -> io::Result<String> {
    if kind == v4 {
        Ok(std::net::Ipv4Addr::from(read::<4>(stream).await?).to_string())
    } else if kind == v6 {
        Ok(format!("[{}]", std::net::Ipv6Addr::from(read::<16>(stream).await?)))
    } else {
        assert_eq!(kind, name);
        let [length] = read(stream).await?;
        text(stream, length).await
    }
}

async fn target(stream: &mut TcpStream, kind: u8, kinds: [u8; 3]) -> io::Result<String> {
    let host = host(stream, kind, kinds).await?;
    Ok(format!("{host}:{}", u16::from_be_bytes(read(stream).await?)))
}

async fn header(stream: &mut TcpStream) -> io::Result<String> {
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        header.push(stream.read_u8().await?);
    }
    Ok(String::from_utf8(header).unwrap())
}

/// Lets another program compute it.
fn run(program: &str, input: &[u8]) -> Vec<u8> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap().stdout
}

/// Stands for TLS, which is macOS's part. The proxy here gets the data as it is.
async fn no_tls(address: SocketAddr, name: String) -> io::Result<DuplexStream> {
    assert_eq!(name, "tls.example");
    let (ours, mut theirs) = duplex(1_000);
    let mut server = TcpStream::connect(address).await?;
    tokio::spawn(async move { copy_bidirectional(&mut theirs, &mut server).await });
    Ok(ours)
}

fn to(target: &str) -> Target {
    let (host, port) = target.rsplit_once(':').unwrap();
    match target.parse() {
        Ok(address) => Target::Address(address),
        Err(_) => Target::Host(host.parse().unwrap(), port.parse().unwrap()),
    }
}

/// Whether everything passes in both directions, and also the end of the data.
async fn passes(address: &str, target: &str) -> Result<(), String> {
    async fn talk(mut stream: impl AsyncRead + AsyncWrite + Unpin) {
        let greeting: [u8; 11] = read(&mut stream).await.unwrap();
        assert_eq!(&greeting, b"220 hello\r\n");
        let data: Vec<u8> = (0..300_000u32).map(|number| (number % 251) as u8).collect();
        let (mut from, mut to) = tokio::io::split(stream);
        let mut back = vec![0; data.len()];
        let (sent, received) = tokio::join!(to.write_all(&data), from.read_exact(&mut back));
        sent.unwrap();
        received.unwrap();
        assert!(back == data, "nothing gets lost or changed");
    }
    let look_up = async |host: Hostname| panic!("it is at an address, not at {host}");
    let connected = proxy(address).connect(&to(target), look_up, TcpStream::connect::<SocketAddr>, no_tls).await;
    match connected.map_err(|error| error.to_string())? {
        ServerStream::Tcp(stream) => talk(stream).await,
        ServerStream::Pipe(stream) => talk(stream).await,
    }
    Ok(())
}

#[tokio::test]
async fn connects_through_a_socks_proxy() {
    let server = FakeProxy::new(Kind::Socks5).await;
    let address = format!("socks5://127.0.0.1:{}", server.port);
    for target in ["www.example.com:443", "203.0.113.7:22", "[2001:db8::7]:80"] {
        assert_eq!(passes(&address, target).await, Ok(()), "{target}");
        assert_eq!(server.asked(), [target]);
    }
    let private = format!("socks5://me:s%3Acret@127.0.0.1:{}", server.port);
    assert_eq!(passes(&private, "www.example.com:443").await, Ok(()));
    assert_eq!(server.asked(), ["me s:cret", "www.example.com:443"]);

    let wrong = format!("socks5://me:guess@127.0.0.1:{}", server.port);
    assert_eq!(passes(&wrong, "a.example:1").await.unwrap_err(), "it doesn’t accept the name and password");
    assert_eq!(passes(&address, "nobody.example:1").await.unwrap_err(), "it can’t reach nobody.example:1");
}

#[tokio::test]
async fn connects_through_an_http_proxy() {
    let server = FakeProxy::new(Kind::Http).await;
    let address = format!("http://127.0.0.1:{}", server.port);
    for target in ["www.example.com:443", "203.0.113.7:22", "[2001:db8::7]:80"] {
        assert_eq!(passes(&address, target).await, Ok(()), "{target}");
        assert_eq!(server.asked(), [format!("CONNECT {target} HTTP/1.1")]);
    }
    let private = |user: &str| format!("http://{user}127.0.0.1:{}", server.port);
    assert_eq!(passes(&private("me:s%3Acret@"), "private.example:443").await, Ok(()));
    assert_eq!(passes(&private(""), "private.example:1").await.unwrap_err(), "it wants a name and a password");
    let problem = passes(&private("me:guess@"), "private.example:1").await.unwrap_err();
    assert_eq!(problem, "it doesn’t accept the name and password");
    assert_eq!(passes(&address, "refused.example:1").await.unwrap_err(), "it answers “403 Forbidden”");
}

#[tokio::test]
async fn connects_through_a_vless_server() {
    let server = FakeProxy::new(Kind::Vless).await;
    let address = format!("vless://{ID}@127.0.0.1:{}?security=tls&type=tcp&sni=tls.example", server.port);
    for target in ["www.example.com:443", "203.0.113.7:22", "[2001:db8::7]:80"] {
        assert_eq!(passes(&address, target).await, Ok(()), "{target}");
        assert_eq!(server.asked(), [format!("0 {} {target}", ID.replace('-', ""))]);
    }
}

#[tokio::test]
async fn connects_through_a_vless_server_over_a_web_socket() {
    let server = FakeProxy::new(Kind::VlessOverWebSocket).await;
    let options = "security=tls&type=ws&sni=tls.example&host=cdn.example&path=%2Fchat%3Fed%3D2048";
    let address = format!("vless://{ID}@127.0.0.1:{}?{options}", server.port);
    assert_eq!(passes(&address, "www.example.com:443").await, Ok(()));
    let target = format!("0 {} www.example.com:443", ID.replace('-', ""));
    assert_eq!(server.asked(), ["GET /chat HTTP/1.1", "cdn.example", &target, "pong hi"]);
}

/// Its error is what `doorman proxy test` says.
#[tokio::test]
async fn says_why_a_proxy_does_not_work() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let problem = passes(&format!("socks5://127.0.0.1:{closed}"), "a.example:1").await.unwrap_err();
    assert_eq!(problem, format!("nothing answers at 127.0.0.1:{closed}"));

    let web_server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = web_server.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = web_server.accept().await.unwrap();
            assert!(stream.read(&mut [0; 1_000]).await.unwrap() > 0);
            stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await.unwrap();
        }
    });
    let problem = async |address: String| passes(&address, "a.example:1").await.unwrap_err();
    assert_eq!(problem(format!("socks5://127.0.0.1:{port}")).await, "it doesn’t speak SOCKS5");
    let web_socket = format!("vless://{ID}@127.0.0.1:{port}?type=ws&sni=tls.example");
    assert_eq!(problem(web_socket).await, "it answers “400 Bad Request”");

    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    tokio::spawn(async move { while silent.accept().await.is_ok() {} });
    assert_eq!(problem(format!("http://127.0.0.1:{port}")).await, "it has closed the connection");
}

#[test]
fn a_proxy_has_a_name() {
    for name in ["work", "my-server_2", "a.b"] {
        assert_eq!(name.parse::<ProxyName>().unwrap().to_string(), name);
    }
    for name in ["", "none", "two words", "a/b", "work:1", &"a".repeat(31)] {
        assert!(name.parse::<ProxyName>().is_err(), "{name}");
    }
}

/// It has the passwords, so nobody else may read it.
#[test]
fn only_root_can_read_the_file_with_the_proxies() {
    let rules = std::env::temp_dir().join(format!("doorman-proxies-{}.rules", std::process::id()));
    let (proxies, file) = (Proxies::new(&rules), rules.with_extension("proxies"));
    let (work, home): (ProxyName, ProxyName) = ("work".parse().unwrap(), "home".parse().unwrap());
    assert_eq!(proxies.list().unwrap(), []);
    assert_eq!(proxies.find(&work).unwrap(), None);
    proxies.add(&work, proxy("socks5://me:s%3Acret@10.0.0.1")).unwrap();
    proxies.add(&home, proxy("http://10.0.0.2")).unwrap();
    proxies.add(&work, proxy("socks5://127.0.0.1")).unwrap();
    let expected = [(home, proxy("http://10.0.0.2")), (work.clone(), proxy("socks5://127.0.0.1"))];
    assert_eq!(proxies.list().unwrap(), expected, "a name stands for one proxy");
    assert_eq!(readers(&file), ONLY_THE_OWNER);
    assert!(proxies.remove(&work).unwrap() && !proxies.remove(&work).unwrap());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "home http://10.0.0.2:80\n");
    std::fs::write(&file, "# mine\nwork carrier-pigeon://10.0.0.1\n").unwrap();
    assert_eq!(proxies.list().unwrap_err().to_string(), format!("{}: line 2 isn’t a proxy", file.display()));
    std::fs::remove_file(file).unwrap();
}

/// The narrowest line counts, as for rules.
#[test]
fn chosen_connections_go_through_a_proxy() {
    let rules: Rules = "\
allow * *
proxy work /Applications/My Chat.app *
proxy home * country:DE
proxy none /Applications/My Chat.app site:example.com
proxy none * *.example.net
proxy home * 203.0.113.7:22
"
    .parse()
    .unwrap();
    let germany = Some("DE".parse().unwrap());
    let way = |app: &str, host: &str, address: &str, country| {
        let host = (host != "-").then(|| host.parse().unwrap());
        let connection =
            Connection { app: app.parse().unwrap(), host, address: address.parse().unwrap(), is_call: false };
        let rule = rules.proxy_rule_for(&connection, country)?;
        Some(rule.proxy.as_ref().map_or("none".to_string(), ProxyName::to_string))
    };
    const CHAT: &str = "/Applications/My Chat.app/Contents/MacOS/Chat";
    assert_eq!(way(CHAT, "a.example.org", "192.0.2.1:443", None).as_deref(), Some("work"));
    assert_eq!(way(CHAT, "www.example.com", "192.0.2.1:443", germany).as_deref(), Some("none"), "an exception");
    assert_eq!(way("/usr/bin/curl", "www.example.com", "192.0.2.1:443", None), None);
    assert_eq!(way("/usr/bin/curl", "www.example.com", "192.0.2.1:443", germany).as_deref(), Some("home"));
    assert_eq!(way("/usr/bin/curl", "a.example.net", "192.0.2.1:443", germany).as_deref(), Some("none"));
    assert_eq!(way(CHAT, "a.example.org", "192.0.2.1:443", germany).as_deref(), Some("home"), "a place is narrower");
    assert_eq!(way("/usr/bin/ssh", "-", "203.0.113.7:22", None).as_deref(), Some("home"));

    // They look up where the proxy is, and let people sign in to a network such as a hotel's.
    for app in [
        "/usr/sbin/mDNSResponder",
        "/System/Library/CoreServices/Captive Network Assistant.app/Contents/MacOS/Captive Network Assistant",
    ] {
        let connection = Connection {
            app: app.parse().unwrap(),
            host: None,
            address: "192.0.2.1:443".parse().unwrap(),
            is_call: false,
        };
        let proxy = |rules: &str| {
            let rules: Rules = rules.parse().unwrap();
            rules.proxy_rule_for(&connection, None).is_some()
        };
        assert!(!proxy("proxy work * *\n"), "a rule for every app isn't about it: {app}");
        assert!(proxy(&format!("proxy work * *\nproxy work {app} *\n")), "{app}");
    }

    assert_eq!(rules.to_string().parse::<Rules>().unwrap(), rules);
    let place = |text: &str| text.parse::<ProxyPlace>().unwrap();
    assert_eq!((place("country:Germany"), place("country:sri lanka")), (place("country:DE"), place("country:LK")));
    assert_eq!(place("country:LK").to_string(), "country:LK");
    assert!("country:Atlantis".parse::<ProxyPlace>().is_err());
    let mut rules = rules;
    let new: ProxyRule = "home /Applications/My Chat.app *".parse().unwrap();
    rules.add_proxy_rule(new.clone());
    assert!(!rules.to_string().contains("proxy work"), "one line for each app and place");
    assert!(rules.remove_proxy_rule(&new.app, &new.place) && !rules.remove_proxy_rule(&new.app, &new.place));
}
