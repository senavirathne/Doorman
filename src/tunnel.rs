//! Connects to a target through a proxy: SOCKS5 (RFC 1928 and 1929), HTTP CONNECT (RFC 9110), and VLESS, also over a
//! WebSocket (RFC 6455).

use std::fmt;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream, duplex, split,
};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::{sleep, timeout};

use crate::connect::{first_that_works, speaks};
use crate::proxy::{Login, Protocol, Proxy, UserId, WebSocket};
use crate::requested_host::is_for_proxy;
use crate::{Connection, Hostname};

/// Until the proxy has connected to the target. A proxy such as Tor takes a while.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);
/// What the data can wait in, in each direction.
const BUFFER: usize = 64 * 1024;
const PORTION: usize = 16 * 1024;
/// Of an answer in HTTP.
const HEADER_LIMIT: usize = 16 * 1024;
/// A WebSocket can't end in one direction only. After the app's last data, the server's can take so long.
const SILENCE: Duration = Duration::from_secs(30);

/// Where a proxy should connect to. It looks up the address of a host by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Host(Hostname, u16),
    Address(SocketAddr),
}

/// Leads to the server, directly or through a proxy.
pub enum ServerStream {
    Tcp(TcpStream),
    Pipe(BufReader<DuplexStream>),
}

impl ServerStream {
    /// Waits until the server says something, and leaves that to be read. False if it leaves without a word.
    pub(crate) async fn speaks(&mut self) -> io::Result<bool> {
        match self {
            Self::Tcp(stream) => speaks(stream).await,
            Self::Pipe(stream) => stream.fill_buf().await.map(|bytes| !bytes.is_empty()),
        }
    }
}

impl Target {
    /// Names the host if the app has, so that the proxy looks up its address. The address says more if that is only the
    /// name of those that hide the real one, or if the app asks a proxy of its own for the host.
    pub(crate) fn of(connection: &Connection, first_bytes: &[u8]) -> Self {
        const HIDDEN: &str = "cloudflare-ech.com";
        let Connection { host, address, .. } = connection;
        match host.as_ref().filter(|host| host.as_str() != HIDDEN && !is_for_proxy(first_bytes)) {
            Some(host) => Self::Host(host.clone(), address.port()),
            None => Self::Address(*address),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Host(host, port) => write!(formatter, "{host}:{port}"),
            Self::Address(address) => write!(formatter, "{address}"),
        }
    }
}

impl Proxy {
    /// Connects to the target. The functions look up the addresses of the proxy's name, and connect to one of them with TLS,
    /// where the certificate has to be for a name. An error says what is wrong with the proxy, such as `it doesn’t accept
    /// the name and password`.
    pub async fn connect<Tls>(
        &self,
        target: &Target,
        look_up: impl AsyncFnOnce(Hostname) -> io::Result<Vec<IpAddr>>,
        with_tls: impl Fn(SocketAddr, String) -> Tls,
    ) -> io::Result<ServerStream>
    where
        Tls: Future<Output = io::Result<DuplexStream>> + Send + 'static,
    {
        let connected = timeout(PATIENCE, async {
            let addresses = self.addresses(look_up).await?;
            let Some(name) = &self.certificate else {
                let connected = first_that_works(addresses.into_iter().map(TcpStream::connect)).await;
                let mut stream = connected.map_err(|error| self.explain(error))?;
                stream.set_nodelay(true)?;
                greet(&mut stream, &self.protocol, target).await?;
                return Ok(ServerStream::Tcp(stream));
            };
            let connect = |address| with_tls(address, name.clone());
            let connected = first_that_works(addresses.into_iter().map(connect)).await;
            let mut stream = connected.map_err(|error| self.explain(error))?;
            let stream = match &self.protocol {
                Protocol::Vless { user: Some(user), web_socket } => {
                    if let Some(web_socket) = web_socket {
                        stream = open_web_socket(stream, web_socket).await?;
                    }
                    open_vless(stream, *user, target).await?
                }
                protocol => {
                    greet(&mut stream, protocol, target).await?;
                    stream
                }
            };
            Ok(ServerStream::Pipe(BufReader::new(stream)))
        });
        let late = |_| problem(format!("nothing answers at {}", self.place()));
        connected.await.map_err(late)?.map_err(|error: io::Error| match error.kind() {
            ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe => {
                problem("it has closed the connection")
            }
            _ => error,
        })
    }

    async fn addresses(
        &self,
        look_up: impl AsyncFnOnce(Hostname) -> io::Result<Vec<IpAddr>>,
    ) -> io::Result<Vec<SocketAddr>> {
        if let Some(address) = self.address() {
            return Ok(vec![address]);
        }
        let unknown = || problem(format!("nobody knows the address of {}", self.host));
        let addresses = look_up(self.host.parse().map_err(|_| unknown())?).await.unwrap_or_default();
        if addresses.is_empty() {
            return Err(unknown());
        }
        Ok(addresses.into_iter().map(|address| SocketAddr::new(address, self.port)).collect())
    }

    fn explain(&self, error: io::Error) -> io::Error {
        match error.kind() {
            ErrorKind::ConnectionRefused | ErrorKind::TimedOut | ErrorKind::HostUnreachable => {
                problem(format!("nothing answers at {}", self.place()))
            }
            ErrorKind::ConnectionReset => problem("it has closed the connection"),
            _ => error,
        }
    }

    /// What is wrong if it has accepted the target, and then closes the connection.
    pub(crate) fn explain_end(&self) -> io::Error {
        problem(match self.protocol {
            Protocol::Vless { .. } => "it has closed the connection. Is the user ID right?", // it never says so
            _ => "it has closed the connection",
        })
    }
}

fn problem(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

/// The proxy works, but not for this target.
fn unreachable(text: String) -> io::Error {
    io::Error::new(ErrorKind::HostUnreachable, text)
}

/// Asks for the target. After that, the stream itself leads there.
async fn greet(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    protocol: &Protocol,
    target: &Target,
) -> io::Result<()> {
    match protocol {
        Protocol::Socks5(login) => greet_socks5(stream, login.as_ref(), target).await,
        Protocol::Http(login) => greet_http(stream, login.as_ref(), target).await,
        Protocol::Vless { .. } => Err(problem("it needs a user ID")),
    }
}

async fn greet_socks5(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    login: Option<&Login>,
    target: &Target,
) -> io::Result<()> {
    const VERSION: u8 = 5;
    const NO_LOGIN: u8 = 0;
    const PASSWORD: u8 = 2;
    const CONNECT: u8 = 1;
    const KINDS: AddressKinds = AddressKinds { v4: 1, name: 3, v6: 4 };
    let methods: &[u8] = if login.is_some() { &[NO_LOGIN, PASSWORD] } else { &[NO_LOGIN] };
    stream.write_all(&[&[VERSION, methods.len() as u8], methods].concat()).await?;
    let [version, method] = read(stream).await?;
    if version != VERSION {
        return Err(problem("it doesn’t speak SOCKS5"));
    }
    match (method, login) {
        (NO_LOGIN, _) => {}
        (PASSWORD, Some(login)) => {
            let password = login.password.as_deref().unwrap_or_default();
            let message = [vec![1], short_text(&login.name)?, short_text(password)?].concat();
            stream.write_all(&message).await?;
            let [_, status] = read(stream).await?;
            if status != 0 {
                return Err(problem(WRONG_PASSWORD));
            }
        }
        (_, None) => return Err(problem(NO_PASSWORD)),
        (_, Some(_)) => return Err(problem(WRONG_PASSWORD)),
    }
    let (host, port) = KINDS.write(target)?;
    stream.write_all(&[&[VERSION, CONNECT, 0], &host[..], &port].concat()).await?;
    let [_, status, _, kind] = read(stream).await?;
    match status {
        0 => {}
        2 => return Err(unreachable(format!("it doesn’t allow {target}"))),
        _ => return Err(unreachable(format!("it can’t reach {target}"))),
    }
    // Its own end of that connection, and a port
    let length = match kind {
        1 => 4,
        4 => 16,
        _ => stream.read_u8().await?.into(),
    };
    stream.read_exact(&mut vec![0; length + 2]).await?;
    Ok(())
}

const NO_PASSWORD: &str = "it wants a name and a password";
const WRONG_PASSWORD: &str = "it doesn’t accept the name and password";

async fn greet_http(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    login: Option<&Login>,
    target: &Target,
) -> io::Result<()> {
    let authorization = login.map(|Login { name, password }| {
        let login = format!("{name}:{}", password.as_deref().unwrap_or_default());
        format!("Proxy-Authorization: Basic {}\r\n", base64(login.as_bytes()))
    });
    let authorization = authorization.unwrap_or_default();
    stream.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{authorization}\r\n").as_bytes()).await?;
    match read_header(stream).await?.status() {
        status if status.starts_with('2') => Ok(()),
        status if status.starts_with("407") => Err(problem(if login.is_some() { WRONG_PASSWORD } else { NO_PASSWORD })),
        status => Err(unreachable(format!("it answers “{status}”"))),
    }
}

/// Of an answer in HTTP.
struct Header(String);

impl Header {
    /// Such as `403 Forbidden`.
    fn status(&self) -> &str {
        self.0.lines().next().and_then(|line| line.split_once(' ')).map_or("", |(_, status)| status.trim())
    }

    fn value(&self, name: &str) -> Option<&str> {
        let fields = self.0.lines().skip(1).filter_map(|line| line.split_once(':'));
        fields.into_iter().find(|(other, _)| other.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
    }
}

/// Reads no further than its end, because the target's first data can follow at once.
async fn read_header(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Header> {
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() == HEADER_LIMIT || (header.len() >= 5 && !header.starts_with(b"HTTP/")) {
            return Err(problem("it doesn’t speak HTTP"));
        }
        header.push(stream.read_u8().await?);
    }
    Ok(Header(String::from_utf8_lossy(&header).into_owned()))
}

/// Asks a VLESS server for the target. Its answer comes with the target's first data, behind a header.
async fn open_vless(stream: DuplexStream, user: UserId, target: &Target) -> io::Result<DuplexStream> {
    const VERSION: u8 = 0;
    const NO_ADDITIONS: u8 = 0;
    const CONNECT: u8 = 1;
    const KINDS: AddressKinds = AddressKinds { v4: 1, name: 2, v6: 3 };
    let (host, port) = KINDS.write(target)?;
    let (mut from, mut to) = split(stream);
    to.write_all(&[&[VERSION], &user.0[..], &[NO_ADDITIONS, CONNECT], &port, &host].concat()).await?;
    let (ours, theirs) = duplex(BUFFER);
    let (mut from_app, mut to_app) = split(theirs);
    tokio::spawn(async move {
        let receiving = async {
            let [version, additions] = read(&mut from).await?;
            if version != VERSION {
                return Err(ErrorKind::InvalidData.into()); // such as a web page for someone that it doesn't know
            }
            from.read_exact(&mut vec![0; additions.into()]).await?;
            copy(&mut from, &mut to_app).await
        };
        let _ = tokio::try_join!(copy(&mut from_app, &mut to), receiving); // the end of the stream tells the app
    });
    Ok(ours)
}

/// Passes everything on, and then the end.
async fn copy(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
    let mut buffer = vec![0; PORTION];
    loop {
        let length = from.read(&mut buffer).await?;
        if length == 0 {
            return to.shutdown().await;
        }
        to.write_all(&buffer[..length]).await?;
        to.flush().await?;
    }
}

const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xa;

async fn open_web_socket(mut stream: DuplexStream, WebSocket { host, path }: &WebSocket) -> io::Result<DuplexStream> {
    let key = base64(&random::<16>());
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await?;
    let header = read_header(&mut stream).await?;
    if !header.status().starts_with("101") {
        return Err(problem(format!("it answers “{}”", header.status())));
    }
    let expected = base64(&sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
    if header.value("Sec-WebSocket-Accept") != Some(&expected) {
        return Err(problem("it doesn’t speak WebSocket"));
    }
    let (ours, theirs) = duplex(BUFFER);
    tokio::spawn(serve_web_socket(stream, theirs));
    Ok(ours)
}

/// Passes the data on in both directions, until the server's has ended.
async fn serve_web_socket(stream: DuplexStream, app: DuplexStream) {
    let ((mut from, to), (mut from_app, mut to_app)) = (split(stream), split(app));
    let to = Mutex::new(to);
    let received = AtomicU64::new(0);
    let sending = async {
        let mut buffer = vec![0; PORTION];
        loop {
            let length = from_app.read(&mut buffer).await?;
            if length == 0 {
                break;
            }
            send_frame(&to, BINARY, &buffer[..length]).await?;
        }
        let mut last = None;
        while last != Some(received.load(Ordering::Relaxed)) {
            last = Some(received.load(Ordering::Relaxed));
            sleep(SILENCE).await;
        }
        send_frame(&to, CLOSE, &[]).await
    };
    let receiving = async {
        loop {
            let [first, second] = read(&mut from).await?;
            let mut left = match second {
                126 => u16::from_be_bytes(read(&mut from).await?).into(),
                127 => u64::from_be_bytes(read(&mut from).await?),
                length @ 0..126 => length.into(),
                _ => return Err(ErrorKind::InvalidData.into()), // only a client hides its data
            };
            match first & 0xf {
                CLOSE => return to_app.shutdown().await,
                kind @ (PING | PONG) => {
                    let mut data = vec![0; (left as usize).min(125)];
                    from.read_exact(&mut data).await?;
                    if kind == PING {
                        send_frame(&to, PONG, &data).await?;
                    }
                }
                _ => {
                    let mut buffer = vec![0; PORTION];
                    while left > 0 {
                        let most = left.min(PORTION as u64) as usize;
                        let length = from.read(&mut buffer[..most]).await?;
                        if length == 0 {
                            return Err(ErrorKind::UnexpectedEof.into());
                        }
                        to_app.write_all(&buffer[..length]).await?;
                        received.fetch_add(length as u64, Ordering::Relaxed);
                        left -= length as u64;
                    }
                }
            }
        }
    };
    // The end of the stream tells the app.
    let _: io::Result<()> = tokio::select! {
        result = receiving => result,
        Err(error) = sending => Err(error),
    };
}

/// A client hides its data with four random bytes, so that no cache on the way takes it for something else.
async fn send_frame(to: &Mutex<impl AsyncWrite + Unpin>, kind: u8, data: &[u8]) -> io::Result<()> {
    const WHOLE: u8 = 0x80;
    const HIDDEN: u8 = 0x80;
    let length = match data.len() {
        length @ 0..126 => vec![HIDDEN | length as u8],
        length => [&[HIDDEN | 126][..], &(length as u16).to_be_bytes()].concat(),
    };
    let mask: [u8; 4] = random();
    let data = data.iter().zip(mask.iter().cycle()).map(|(byte, mask)| byte ^ mask);
    let frame: Vec<u8> = [WHOLE | kind].into_iter().chain(length).chain(mask).chain(data).collect();
    let mut to = to.lock().await;
    to.write_all(&frame).await?;
    to.flush().await
}

/// The numbers that a protocol has for the kinds of addresses.
struct AddressKinds {
    v4: u8,
    name: u8,
    v6: u8,
}

impl AddressKinds {
    /// The kind with the address, and the port.
    fn write(&self, target: &Target) -> io::Result<(Vec<u8>, [u8; 2])> {
        let (host, port) = match target {
            Target::Host(host, port) => ([vec![self.name], short_text(host.as_str())?].concat(), *port),
            Target::Address(address) => {
                let host = match address.ip() {
                    IpAddr::V4(address) => [&[self.v4][..], &address.octets()].concat(),
                    IpAddr::V6(address) => [&[self.v6][..], &address.octets()].concat(),
                };
                (host, address.port())
            }
        };
        Ok((host, port.to_be_bytes()))
    }
}

/// With its length in front.
fn short_text(text: &str) -> io::Result<Vec<u8>> {
    let length = u8::try_from(text.len()).map_err(|_| problem("the name or the password is too long for it"))?;
    Ok([&[length], text.as_bytes()].concat())
}

async fn read<const LENGTH: usize>(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}

fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    // SAFETY: the buffer has the stated length.
    let result = unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), LENGTH) };
    assert_eq!(result, 0, "the kernel has random numbers for so few bytes");
    bytes
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let encode = |bytes: &[u8]| {
        let number = bytes.iter().chain(&[0; 2]).take(3).fold(0, |number, byte| number << 8 | usize::from(*byte));
        let letter = |place: usize| char::from(LETTERS[number >> (18 - 6 * place) & 63]);
        std::array::from_fn::<char, 4, _>(|place| if place <= bytes.len() { letter(place) } else { '=' })
    };
    bytes.chunks(3).flat_map(encode).collect()
}

/// Only what the WebSocket protocol needs it for. It isn't safe for signatures any more. FIPS 180-4.
fn sha1(message: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut padded = [message, &[0x80]].concat();
    padded.resize((message.len() + 9).next_multiple_of(64) - 8, 0);
    padded.extend((message.len() as u64 * 8).to_be_bytes());
    for block in padded.chunks(64) {
        let mut words: Vec<u32> =
            block.chunks(4).map(|word| u32::from_be_bytes(word.try_into().expect("four bytes"))).collect();
        for index in 16..80 {
            words.push((words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16]).rotate_left(1));
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (index, word) in words.iter().enumerate() {
            let (mix, constant) = match index {
                0..20 => (b & c | !b & d, 0x5a82_7999),
                20..40 => (b ^ c ^ d, 0x6ed9_eba1),
                40..60 => (b & c | b & d | c & d, 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(mix).wrapping_add(e).wrapping_add(constant).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (sum, new) in state.iter_mut().zip([a, b, c, d, e]) {
            *sum = sum.wrapping_add(new);
        }
    }
    let mut digest = [0; 20];
    digest.chunks_mut(4).zip(state).for_each(|(bytes, word)| bytes.copy_from_slice(&word.to_be_bytes()));
    digest
}
