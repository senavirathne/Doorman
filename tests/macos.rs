//! Real apps, real sites and the real packet filter. These tests need root and the internet, and they
//! take over the Mac's network while they run, so they only run when asked for:
//!
//!   cargo test --config 'target."cfg(unix)".runner = "sudo"' --test macos -- --ignored --test-threads 1

#![cfg(target_os = "macos")]

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::iter;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use doorman::{ACTIVITY_SOCKET, Activity, AppPath, Days, Log, LoggedConnection, PlaceUse, Signer};

const RULES: &str = "/var/run/doorman-test.rules";
/// Almost a megabyte.
const LARGE_FILE: &str = "https://static.rust-lang.org/dist/channel-rust-1.90.0.toml";
static PAGE: [u8; 1_000_000] = [b'x'; 1_000_000];

/// The firewall, running until the end of a test.
struct Doorman {
    process: Child,
    log: Receiver<String>,
}

impl Doorman {
    /// `allow * *` keeps the rest of the Mac online, including the agent that runs these tests.
    fn start(rules: &str) -> Self {
        fs::write(RULES, format!("allow * *\n{rules}\n")).unwrap();
        let mut process = doorman(&["run"]).stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, log) = channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                eprintln!("doorman: {line}");
                let _ = sender.send(line);
            }
        });
        let doorman = Self { process, log };
        doorman.expect("started");
        doorman
    }

    /// Waits for a line in the log, skipping the ones about other apps.
    fn expect(&self, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let next_line = || self.log.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok();
        assert!(iter::from_fn(next_line).any(|line| line == expected), "no {expected:?} in the log");
    }
}

impl Drop for Doorman {
    /// Stops it as launchd does, so it puts the network back.
    fn drop(&mut self) {
        run("/bin/kill", &[&self.process.id().to_string()]);
        self.process.wait().unwrap();
        fs::remove_file(RULES).unwrap();
    }
}

fn doorman(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doorman"));
    command.args(["--rules", RULES]).args(arguments);
    command
}

/// Shows and returns what a program prints.
fn run(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    let text = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
    eprintln!("{program} {}: {:.200}", arguments.join(" "), text.trim());
    text
}

fn curl(arguments: &[&str]) -> String {
    run("/usr/bin/curl", &[&["--silent", "--show-error", "--max-time", "15"], arguments].concat())
}

fn loads_with_curl(url: &str) -> bool {
    !curl(&[url]).contains("curl: (") // how its error messages start
}

/// Fails if curl doesn't get this page. If another curl, at the same time and past Doorman, doesn't get it either, the
/// network is down for a moment, as happens on GitHub's Macs. That says nothing about Doorman, so then this tries again.
fn assert_loads(url: &str) {
    const DOORMANS_OWN_GROUP: u32 = 28462;
    for _ in 0..4 {
        let mut past_doorman = Command::new("/usr/bin/curl");
        past_doorman.gid(DOORMANS_OWN_GROUP).args(["--silent", "--max-time", "15", "--output", "/dev/null", url]);
        let mut past_doorman = past_doorman.spawn().unwrap();
        let loads = loads_with_curl(url);
        let loads_past_doorman = past_doorman.wait().unwrap().success();
        if loads {
            return;
        }
        assert!(!loads_past_doorman, "{url} only loads past Doorman");
        eprintln!("the network is down");
    }
    panic!("the network is down");
}

/// nscurl uses URLSession, as most Mac apps do.
fn loads_with_urlsession(url: &str) -> bool {
    run("/usr/bin/nscurl", &[url]).contains("<html")
}

/// Asks for a page from this test's own process.
fn request(address: &str) -> io::Result<usize> {
    let mut server = TcpStream::connect(address)?;
    server.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
    server.read(&mut [0; 100])
}

/// The path of this test's own process.
fn this_program() -> String {
    env::current_exe().unwrap().canonicalize().unwrap().into_os_string().into_string().unwrap()
}

/// Whether an app that starts a QUIC connection gets an answer. It must be Doorman's, because a server ignores
/// a packet as short as this one.
fn refuses_quic(address: &str) -> bool {
    let socket = UdpSocket::bind(if address.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" }).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    socket.connect(address).unwrap();
    socket.send(b"\xc0\x00\x00\x00\x01\x00\x00").unwrap(); // version 1, without connection ids
    socket.recv(&mut [0; 100]).is_ok()
}

fn wait_until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "still waiting after 10 seconds");
        thread::sleep(Duration::from_millis(200));
    }
}

/// An IPv6 network at en0, where this Mac has the address 2001:db8::5. Nothing at 2001:db8:1::/48 answers.
struct DeadNetwork;

impl DeadNetwork {
    fn new() -> Self {
        run("/sbin/ifconfig", &["en0", "inet6", "2001:db8::5", "prefixlen", "64", "alias"]);
        run("/sbin/route", &["-n", "add", "-inet6", "2001:db8:1::", "-prefixlen", "48", "2001:db8::1"]);
        // The kernel doesn't use the address until it knows that no other device has it.
        wait_until(|| !run("/sbin/ifconfig", &["en0", "inet6"]).contains("tentative"));
        Self
    }
}

impl Drop for DeadNetwork {
    fn drop(&mut self) {
        run("/sbin/route", &["-n", "delete", "-inet6", "2001:db8:1::", "-prefixlen", "48"]);
        run("/sbin/ifconfig", &["en0", "inet6", "2001:db8::5", "-alias"]);
    }
}

/// A SOCKS proxy in System Settings, for these networks, at an address where nothing answers.
struct SystemProxy(Vec<String>);

impl SystemProxy {
    const SETTINGS: &str = "/usr/sbin/networksetup";

    fn new() -> Self {
        let networks = run(Self::SETTINGS, &["-listallnetworkservices"]);
        let networks: Vec<String> = networks.lines().skip(1).map(|name| name.trim_start_matches('*').into()).collect();
        for network in &networks {
            run(Self::SETTINGS, &["-setsocksfirewallproxy", network, "127.0.0.1", "9"]);
        }
        Self(networks)
    }
}

impl Drop for SystemProxy {
    fn drop(&mut self) {
        for network in &self.0 {
            run(Self::SETTINGS, &["-setsocksfirewallproxystate", network, "off"]);
        }
    }
}

/// Gives a host two addresses. This has what `/etc/hosts` contained before.
struct TwoAddresses(String);

impl TwoAddresses {
    fn new(host: &str, addresses: [&str; 2]) -> Self {
        let before = fs::read_to_string("/etc/hosts").unwrap();
        fs::write("/etc/hosts", format!("{before}\n{} {host}\n{} {host}\n", addresses[0], addresses[1])).unwrap();
        let has_all = |found: Vec<SocketAddr>| {
            addresses.iter().all(|wanted| found.iter().any(|address| address.ip().to_string() == *wanted))
        };
        wait_until(|| (host, 80).to_socket_addrs().is_ok_and(|found| has_all(found.collect())));
        Self(before)
    }
}

impl Drop for TwoAddresses {
    fn drop(&mut self) {
        fs::write("/etc/hosts", &self.0).unwrap();
    }
}

/// Answers every request with a page, and returns its port.
fn serve_page(address: &str) -> u16 {
    let server = TcpListener::bind(address).unwrap();
    let port = server.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in server.incoming().map_while(Result::ok) {
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(&PAGE);
        }
    });
    port
}

/// This Mac's address on the local network.
fn own_address() -> IpAddr {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("1.1.1.1:53").unwrap();
    socket.local_addr().unwrap().ip()
}

#[test]
#[ignore = "takes over the network"]
fn blocks_one_app_and_leaves_the_others_alone() {
    let doorman = Doorman::start("block /usr/bin/curl example.com");
    assert!(!loads_with_curl("https://example.com"));
    doorman.expect("block /usr/bin/curl example.com:443");
    assert_loads("https://www.iana.org");
    doorman.expect("allow /usr/bin/curl www.iana.org:443");
    assert!(loads_with_urlsession("https://example.com"));
    doorman.expect("allow /usr/bin/nscurl example.com:443");
}

/// The list says which sites someone visits.
#[test]
#[ignore = "takes over the network"]
fn shows_the_latest_connections_to_administrators_only() {
    let _doorman = Doorman::start("block /usr/bin/curl *");
    assert!(!loads_with_curl("https://example.com"));
    let list_for =
        |user: &str| run("/bin/sh", &["-c", &format!("echo activity | sudo -u {user} nc -U {ACTIVITY_SOCKET}")]);
    assert!(list_for("root").contains("block /usr/bin/curl example.com:443\t"));
    assert_eq!(list_for("nobody"), "");
}

/// This explains a connection that nobody expects.
#[test]
#[ignore = "takes over the network"]
fn logs_the_script_behind_a_connection() {
    let _doorman = Doorman::start("");
    let script = "/var/run/doorman-test.sh";
    fs::write(script, "/usr/bin/curl --silent --output /dev/null 'http://example.com/page?secret'\nexit 0\n").unwrap();
    run("/bin/bash", &[script]);
    fs::remove_file(script).unwrap();
    let log: Vec<LoggedConnection> = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap().collect();
    let last = log.iter().rfind(|connection| connection.program.as_str() == "/usr/bin/curl").unwrap();
    assert!(last.started_by.starts_with(&format!("{script} (/bin/bash) < {}", this_program())), "{last}");
    assert_eq!(last.url().as_deref(), Some("http://example.com/page"));
    assert_eq!(last.signer, Some(Signer::Apple));
    assert!(last.sent > 50 && last.received > 100, "{last}");
}

fn data_used_by_curl() -> u64 {
    thread::sleep(Duration::from_millis(1500)); // until the last second is added
    let data = Activity::read(ACTIVITY_SOCKET).unwrap().data;
    data.iter().find(|data| data.app.as_str() == "/usr/bin/curl").map_or(0, |data| data.today)
}

/// The site offers HTTP/3, so the app tries QUIC as well, and gives up when both have failed.
#[test]
#[ignore = "takes over the network"]
fn an_app_that_uses_apples_networking_gives_up_at_once() {
    let doorman = Doorman::start("block /usr/bin/nscurl *");
    let start = Instant::now();
    assert!(!loads_with_urlsession("https://example.com"));
    let wait = start.elapsed();
    doorman.expect("block /usr/bin/nscurl example.com:443");
    assert!(wait < Duration::from_secs(5), "nscurl took {wait:?} to give up:\n{}", system_log("nscurl"));
}

/// Programs on .NET and Java connect this way.
#[test]
#[ignore = "takes over the network"]
fn identifies_an_app_that_reaches_ipv4_through_an_ipv6_socket() {
    let app = this_program();
    let doorman = Doorman::start(&format!("block {app} *"));
    assert!(request("[::ffff:1.1.1.1]:80").is_err());
    doorman.expect(&format!("block {app} 1.1.1.1:80"));
}

/// An update can delete a program that is still running.
#[test]
#[ignore = "takes over the network"]
fn identifies_an_app_whose_file_is_gone() {
    let app = this_program();
    let copy = format!("{app}.copy");
    let doorman = Doorman::start(&format!("block {app} *"));
    fs::copy(&app, &copy).unwrap();
    fs::remove_file(&app).unwrap();
    let result = request("1.1.1.1:80");
    fs::rename(&copy, &app).unwrap();
    assert!(result.is_err());
    doorman.expect(&format!("block {app} 1.1.1.1:80"));
}

/// While it exists, macOS can't check signatures.
struct NoChecks;

impl NoChecks {
    fn new() -> Self {
        run("/usr/bin/killall", &["-STOP", "trustd"]);
        Self
    }
}

impl Drop for NoChecks {
    fn drop(&mut self) {
        run("/usr/bin/killall", &["-CONT", "trustd"]);
    }
}

/// A program that its developer has signed. GitHub's Macs have it.
fn signed_program() -> String {
    let tools =
        env::var("RUNNER_TOOL_CACHE").expect("RUNNER_TOOL_CACHE is a folder with node/<version>/<chip>/bin/node");
    let found = run("/usr/bin/find", &[&format!("{tools}/node"), "-path", "*/bin/node"]);
    found.lines().next().expect("a version of Node.js").to_string()
}

/// macOS sometimes takes many seconds for that. Only an app that has a rule of its own has to wait. What is a part of
/// macOS never does, because the kernel knows it.
#[test]
#[ignore = "takes over the network"]
fn an_app_connects_while_macos_checks_its_signature() {
    const LOAD: &str = "setTimeout(process.exit, 5000);
        require('http').get('http://1.1.1.1', () => { console.log('loaded'); process.exit() })";
    let app = signed_program();
    let folder = app.strip_suffix("/node").unwrap();
    let loads_at_once = || run(&app, &["-e", LOAD]).contains("loaded");
    run(&app, &["--version"]); // when a program runs for the first time, macOS checks it itself
    {
        let _doorman = Doorman::start(&format!("block * *\nallow {folder} *\nallow /usr/bin/curl *"));
        let _no_checks = NoChecks::new();
        assert!(loads_at_once(), "the rule is about more than this app");
        let result = curl(&["--max-time", "5", "http://1.1.1.1"]);
        assert!(!result.contains("curl: ("), "curl is a part of macOS");
    }
    let _doorman = Doorman::start(&format!("block * *\nallow {app} *"));
    let no_checks = NoChecks::new();
    let result = loads_at_once();
    drop(no_checks);
    assert!(!result, "nobody has checked who has signed it");
    assert!(loads_at_once());
}

/// What a program wrote to the system log in the last minute.
fn system_log(process: &str) -> String {
    let filter = format!("process == \"{process}\"");
    run("/usr/bin/log", &["show", "--last", "1m", "--info", "--debug", "--style", "compact", "--predicate", &filter])
}

#[test]
#[ignore = "takes over the network"]
fn tells_ports_and_addresses_apart() {
    let _doorman = Doorman::start("block /usr/bin/curl example.com:80\nblock /usr/bin/curl 1.1.1.1");
    assert!(!loads_with_curl("http://example.com"));
    assert_loads("https://example.com");
    assert!(!loads_with_curl("https://1.1.1.1"));
    assert_loads("https://1.0.0.1");
}

#[test]
#[ignore = "takes over the network"]
fn a_change_applies_to_the_next_connection() {
    let _doorman = Doorman::start("");
    assert_loads("https://example.com");
    assert!(doorman(&["block", "/usr/bin/curl"]).status().unwrap().success());
    assert!(!loads_with_curl("https://example.com"));
    assert!(doorman(&["remove", "/usr/bin/curl"]).status().unwrap().success());
    assert_loads("https://example.com");
}

/// Apps then use TCP, where Doorman can see them.
#[test]
#[ignore = "takes over the network"]
fn refuses_quic_and_no_other_udp() {
    let _doorman = Doorman::start("");
    assert!(refuses_quic("1.1.1.1:443"));
    assert!(run("/usr/bin/dig", &["@1.1.1.1", "+short", "example.com"]).contains('.'));
}

/// They don't pass through Doorman, but pf counts them, with 28 bytes for the headers of each packet.
#[test]
#[ignore = "takes over the network"]
fn counts_calls_and_games() {
    let _doorman = Doorman::start("");
    let app: AppPath = this_program().parse().unwrap();
    let counted = || {
        let activity = Activity::read(ACTIVITY_SOCKET).unwrap();
        let is_theirs = |place: &&PlaceUse| place.data.app == app && place.host.is_none();
        activity.places.iter().find(is_theirs).map_or(0, |place| place.data.today)
    };
    thread::sleep(Duration::from_secs(2)); // what is there at Doorman's first look isn't new
    let before = counted();
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    for _ in 0..100 {
        socket.send_to(&[7; 1000], "203.0.113.7:3478").unwrap(); // nobody has this address
        thread::sleep(Duration::from_millis(1));
    }
    wait_until(|| counted() == before + 102_800);
}

/// One end of a call.
struct Call(UdpSocket);

impl Call {
    fn to(address: &str) -> Self {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        socket.connect(address).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        Self(socket)
    }

    /// Whether macOS takes everything that someone says in half a second.
    fn talks(&self) -> bool {
        let sent = (0..10).filter(|_| {
            thread::sleep(Duration::from_millis(50));
            self.0.send(&[7; 1000]).is_ok()
        });
        sent.count() == 10
    }

    /// The last that the other end says within a second. In the tunnel, that is what it has heard last, again and again.
    fn hears(&self) -> Option<[u8; 4]> {
        let start = Instant::now();
        let next = || {
            let mut word = [0; 4];
            self.0.recv(&mut word).is_ok().then_some(word)
        };
        iter::repeat_with(next).take_while(|_| start.elapsed() < Duration::from_secs(1)).flatten().last()
    }

    /// Whether the other end hears something new, and can be heard.
    fn is_answered(&self, word: [u8; 4]) -> bool {
        let _ = self.0.send(&word);
        self.hears() == Some(word)
    }
}

/// An address in the network of this Mac that has nobody. As if there were a phone, macOS sends what is for it.
struct Phone(String);

impl Phone {
    fn new() -> Self {
        let IpAddr::V4(own) = own_address() else { panic!("no IPv4 address") };
        let [a, b, c, last] = own.octets();
        let phone = Self(format!("{a}.{b}.{c}.{}", if last == 250 { 251 } else { 250 }));
        run("/usr/sbin/arp", &["-s", &phone.0, "02:00:00:00:00:07"]);
        phone
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        run("/usr/sbin/arp", &["-d", &self.0]);
    }
}

/// Apps call a phone in the same network directly. The app hears at once that it can't. When it may connect again, the
/// same call goes on.
#[test]
#[ignore = "takes over the network"]
fn a_call_of_a_blocked_app_stops() {
    let doorman = Doorman::start("");
    let (program, phone) = (this_program(), Phone::new());
    let change = |action: &str| assert!(self::doorman(&[action, &program]).status().unwrap().success());
    // Nobody has the first address.
    for address in ["203.0.113.7:3478", &format!("{}:37145", phone.0)] {
        let call = Call::to(address);
        assert!(call.talks() && call.talks() && call.talks(), "{address}");
        change("block");
        wait_until(|| !call.talks());
        doorman.expect(&format!("block {program} {address}"));
        assert!(!call.talks(), "pf doesn't forget it");
        assert!(run("/usr/bin/dig", &["@1.1.1.1", "+short", "example.com"]).contains('.'), "others go on");
        change("remove");
        wait_until(|| call.talks());
    }
}

/// A connection that an app keeps open, as for its messages.
struct Messages(TcpStream);

impl Messages {
    fn to(server: &str) -> Self {
        let connection = TcpStream::connect(server).unwrap();
        connection.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        Self(connection)
    }

    /// Whether the server answers once more.
    fn go_on(&self) -> bool {
        let is_sent = (&self.0).write_all(b"HEAD / HTTP/1.1\r\nHost: 1.1.1.1\r\n\r\n").is_ok();
        is_sent && BufReader::new(&self.0).lines().map_while(Result::ok).any(|line| line.is_empty())
    }
}

/// Its other connections go on, except to the server of the call, where it could go on over TCP.
#[test]
#[ignore = "takes over the network"]
fn only_the_calls_of_an_app_stop() {
    let doorman = Doorman::start("");
    let program = this_program();
    let change = |action: &str| assert!(self::doorman(&[action, &program, "calls"]).status().unwrap().success());
    let messages = Messages::to("1.1.1.1:80");
    let call = Call::to("203.0.113.7:3478"); // nobody has this address
    assert!(call.talks() && call.talks() && call.talks());
    change("block");
    wait_until(|| !call.talks());
    doorman.expect(&format!("block {program} 203.0.113.7:3478"));
    assert!(messages.go_on());

    // Apps try QUIC too, which Doorman refuses at once. This isn't really QUIC, so Doorman has the time to see it.
    let quic = Call::to("1.1.1.1:443");
    assert!(quic.talks() && quic.talks() && quic.talks() && quic.talks());
    assert!(messages.go_on(), "that is no call, and stops nothing else");
    request("1.1.1.1:80").unwrap();
    doorman.expect(&format!("allow {program} 1.1.1.1:80"));
    assert!(request("203.0.113.7:80").is_err());
    doorman.expect(&format!("block {program} 203.0.113.7:80"));
    change("remove");
    wait_until(|| call.talks());
}

/// As when an app connects during an update of Doorman. Such a connection can last for hours.
#[test]
#[ignore = "takes over the network"]
fn a_connection_from_before_its_start_ends_with_its_app() {
    let messages = Messages::to("1.1.1.1:80");
    assert!(messages.go_on());
    let doorman = Doorman::start("");
    let program = this_program();
    let change = |action: &str| assert!(self::doorman(&[action, &program]).status().unwrap().success());
    thread::sleep(Duration::from_secs(2));
    assert!(messages.go_on(), "an allowed one goes on");
    change("block");
    doorman.expect(&format!("block {program} 1.1.1.1:80"));
    thread::sleep(Duration::from_millis(500)); // until pf has the rules
    let start = Instant::now();
    assert!(!messages.go_on());
    assert!(start.elapsed() < Duration::from_secs(1), "the app hears it, and doesn't wait for an answer");
    change("remove");
    assert!(Messages::to("1.1.1.1:80").go_on());
}

/// Some apps use every network that the Mac has. One call is with the other end of the tunnel, the next goes through the
/// VPN, and the last one goes past it.
#[test]
#[ignore = "takes over the network"]
fn a_call_of_a_blocked_app_stops_in_and_past_a_vpn() {
    let _doorman = Doorman::start("");
    let _vpn = vpn("10.99.0.1");
    let program = this_program();
    let change = |action: &str| assert!(self::doorman(&[action, &program]).status().unwrap().success());
    let in_vpn = ["10.99.0.1:37145", "203.0.113.8:37145"].map(Call::to);
    let past_vpn = Call::to("203.0.113.7:3478");
    in_vpn.iter().for_each(|call| wait_until(|| call.is_answered(*b"one.")));
    assert!(past_vpn.talks());
    thread::sleep(Duration::from_secs(2)); // so that Doorman knows them from before

    change("block");
    in_vpn.iter().for_each(|call| wait_until(|| !call.is_answered(*b"two.")));
    wait_until(|| !past_vpn.talks());
    for call in &in_vpn {
        assert!(!call.is_answered(*b"no!!") && call.hears().is_none(), "nobody can be heard");
    }
    change("remove");
    for call in &in_vpn {
        wait_until(|| {
            call.hears().is_some_and(|word| {
                assert_ne!(word, *b"no!!", "that was said while the app was blocked");
                true
            })
        });
        wait_until(|| call.is_answered(*b"yes."));
    }
    wait_until(|| past_vpn.talks());
}

/// Programs that a test needs, until it ends.
struct Helper(Child);

impl Helper {
    fn start(program: &str, arguments: &[&str]) -> Self {
        eprintln!("starts {program} {}", arguments.join(" "));
        Self(Command::new(program).args(arguments).stdout(Stdio::piped()).spawn().unwrap())
    }

    /// Waits until something answers at this port.
    fn at(self, port: u16) -> Self {
        wait_until(|| TcpStream::connect(("127.0.0.1", port)).is_ok());
        self
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The proxies are on this Mac: SSH with `-D`, and the one of `tests/proxies.py` with TLS. With XRAY=<path>, also a
/// VLESS server. Their own connections go directly.
#[test]
#[ignore = "takes over the network"]
fn chosen_apps_connect_through_a_proxy() {
    let _doorman = Doorman::start("");
    let folder = PathBuf::from("/private/tmp/doorman-proxies"); // the one of root is closed to SSH, which isn't root here
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| folder.join(name).to_str().unwrap().to_string();
    let change = |arguments: &[&str]| {
        let output = doorman(arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    let asked = || fs::read_to_string(file("asked")).unwrap_or_default();

    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/proxies.py");
    let _with_tls = Helper::start("/usr/bin/python3", &[script, folder.to_str().unwrap()]).at(18443);
    run("/usr/bin/security", &["authorizationdb", "write", "com.apple.trust-settings.admin", "allow"]);
    let keychain = "/Library/Keychains/System.keychain";
    run("/usr/bin/security", &["add-trusted-cert", "-d", "-r", "trustRoot", "-k", keychain, &file("ca.pem")]);
    change(&["proxy", "add", "tls", "https://me:secret@localhost:18443"]);
    assert!(change(&["proxy", "test", "tls"]).starts_with("The proxy tls works."));
    change(&["proxy", "use", "tls", "/usr/bin/curl"]);
    assert_loads("https://example.com");
    assert_eq!(asked(), "captive.apple.com:80\nexample.com:443\n");
    assert!(loads_with_urlsession("https://example.com"));
    assert_eq!(asked().lines().count(), 2, "another app connects directly");
    change(&["proxy", "use", "tls", "*"]);
    assert!(loads_with_urlsession("https://example.com"), "the proxy's own connections go directly");
    assert_eq!(asked().lines().count(), 3);
    change(&["proxy", "forget", "*"]);

    // Its certificate is for another name.
    change(&["proxy", "add", "tls", "https://me:secret@127.0.0.1:18443"]);
    assert!(!loads_with_curl("https://example.com"), "it never connects directly instead");
    let problem = doorman(&["proxy", "test", "tls"]).output().unwrap().stderr;
    assert_eq!(String::from_utf8(problem).unwrap(), "doorman: its certificate isn’t valid\n");

    // SSH connects to this Mac itself, so another program makes the connections.
    let user = env::var("SUDO_USER").unwrap();
    let ssh = |name: &str| run("/usr/bin/ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", &file(name)]);
    ssh("host");
    ssh("me");
    run("/usr/sbin/chown", &["-R", &user, folder.to_str().unwrap()]);
    let options =
        format!("HostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\n", file("host"), file("me.pub"));
    fs::write(file("sshd.conf"), options).unwrap();
    let (as_user, config, key) = (["-u", &user], file("sshd.conf"), file("me"));
    let server = [&as_user[..], &["/usr/sbin/sshd", "-D", "-p", "18022", "-f", &config]].concat();
    let _server = Helper::start("/usr/bin/sudo", &server).at(18022);
    let known = ["-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null"];
    let client = ["/usr/bin/ssh", "-N", "-D", "18080", "-p", "18022", "-i", &key];
    let client = [&as_user[..], &client, &known, &["127.0.0.1"]].concat();
    let _client = Helper::start("/usr/bin/sudo", &client).at(18080);
    change(&["proxy", "add", "ssh", "socks5://127.0.0.1:18080"]);
    change(&["proxy", "use", "ssh", "/usr/bin/curl"]);
    assert!(change(&["proxy", "test", "ssh"]).starts_with("The proxy ssh works."));
    assert_loads("https://example.com");
    let log = change(&["log"]);
    assert!(log.lines().any(|line| line.starts_with("/usr/bin/curl,") && line.ends_with(",ssh")), "{log}");

    if let Ok(xray) = env::var("XRAY") {
        const ID: &str = "d342d11e-d424-4583-b36e-524ab1f0afa4";
        let inbound = |port: u16, network: &str| {
            let tls = format!(
                r#"{{"certificates":[{{"certificateFile":"{}","keyFile":"{}"}}]}}"#,
                file("server.pem"),
                file("server.key")
            );
            format!(
                r#"{{"listen":"0.0.0.0","port":{port},"protocol":"vless","settings":{{"clients":[{{"id":"{ID}"}}],"decryption":"none"}},"streamSettings":{{"network":"{network}","security":"tls","tlsSettings":{tls},"wsSettings":{{"path":"/chat"}}}}}}"#
            )
        };
        let config = format!(
            r#"{{"inbounds":[{},{}],"outbounds":[{{"protocol":"freedom"}}]}}"#,
            inbound(18444, "tcp"),
            inbound(18445, "ws")
        );
        fs::write(file("xray.json"), config).unwrap();
        let _server = Helper::start(&xray, &["run", "-c", &file("xray.json")]).at(18445);
        for address in [
            format!("vless://{ID}@localhost:18444?security=tls&type=tcp"),
            format!("vless://{ID}@localhost:18445?security=tls&type=ws&path=%2Fchat"),
        ] {
            change(&["proxy", "add", "ssh", &address]);
            assert!(change(&["proxy", "test", "ssh"]).starts_with("The proxy ssh works."));
            change(&["proxy", "use", "ssh", "*"]);
            assert_loads("https://example.com");
            assert!(loads_with_urlsession("https://example.com"));
            let large = curl(&["--output", "/dev/null", "--write-out", "%{size_download}", LARGE_FILE]);
            assert!(large.trim().parse::<u64>().unwrap() > 900_000, "{large}");
        }
        let data = change(&["data"]);
        assert!(data.contains("/usr/bin/curl") && !data.contains(&xray), "it counts once, for the app: {data}");
        {
            // It could be a program whose connections come back to Doorman.
            let _other = SystemProxy::new();
            change(&["proxy", "add", "ssh", &format!("vless://{ID}@{}:18444?sni=localhost", own_address())]);
            assert!(change(&["proxy", "test", "ssh"]).starts_with("The proxy ssh works."));
        }
        let stranger = format!("vless://{}@localhost:18444", ID.replace('d', "e"));
        change(&["proxy", "add", "ssh", &stranger]);
        let problem = doorman(&["proxy", "test", "ssh"]).output().unwrap().stderr;
        let problem = String::from_utf8(problem).unwrap();
        assert_eq!(problem, "doorman: it has closed the connection. Is the user ID right?\n");
    }
    run("/usr/bin/security", &["delete-certificate", "-c", "Doorman Test CA", keychain]);
    fs::remove_file("/var/run/doorman-test.proxies").unwrap();
}

#[test]
#[ignore = "takes over the network"]
fn leaves_connections_within_this_mac_alone() {
    let doorman = Doorman::start("block /usr/bin/curl *");
    let port = serve_page("0.0.0.0:0");
    assert_loads(&format!("http://127.0.0.1:{port}"));
    assert_loads(&format!("http://{}:{port}", own_address()));

    // An address that the Mac gets later, as on another network, and one that it no longer has.
    let url = format!("http://198.51.100.7:{port}");
    run("/sbin/ifconfig", &["lo0", "alias", "198.51.100.7/32"]);
    thread::sleep(Duration::from_secs(1));
    let loads = loads_with_curl(&url);
    run("/sbin/ifconfig", &["lo0", "-alias", "198.51.100.7"]);
    thread::sleep(Duration::from_secs(1));
    assert!(loads);
    assert!(!loads_with_curl(&url));
    doorman.expect(&format!("block /usr/bin/curl 198.51.100.7:{port}"));
}

/// `tests/vpn.py` says how it works.
fn vpn(other_end: &str) -> Helper {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vpn.py");
    let vpn = Helper::start("/usr/bin/python3", &[script, other_end]);
    wait_until(|| run("/sbin/route", &["-n", "get", "203.0.113.8"]).contains("interface: utun42"));
    vpn
}

/// The VPN comes and goes while Doorman runs. macOS itself would send Doorman's answers to an app into the tunnel.
#[test]
#[ignore = "takes over the network"]
fn apps_connect_through_a_vpn() {
    let doorman = Doorman::start("");
    let before = network_settings();
    for other_end in ["10.99.0.1", "10.99.0.2"] {
        let vpn = vpn(other_end);
        thread::sleep(Duration::from_secs(1)); // so that Doorman knows the new addresses
        let sites = [
            format!("203.0.113.8:{}", serve_page("10.99.0.2:0")),
            format!("[2001:db8:3::8]:{}", serve_page("[2001:db8:2::2]:0")),
        ];
        for site in sites {
            let url = format!("http://{site}");
            let size = curl(&["--output", "/dev/null", "--write-out", "%{size_download}", &url]);
            assert_eq!(size, PAGE.len().to_string(), "{other_end} is at the other end");
            doorman.expect(&format!("allow /usr/bin/curl {site}"));
        }
        assert!(refuses_quic("[2001:db8:3::8]:443"));
        assert!(refuses_quic("192.0.2.1:443"), "this is how Doorman checks its rules");
        assert!(gets_packets(5556), "through the tunnel");
        assert!(!gets_packets(5555), "from another network");
        drop(vpn);
        wait_until(|| network_settings() == before);
    }
}

/// Whether anything comes to this port of this Mac's address in the VPN.
fn gets_packets(port: u16) -> bool {
    let socket = UdpSocket::bind(("2001:db8:2::2", port)).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    socket.recv(&mut [0; 100]).is_ok()
}

/// The runner has no IPv6 internet, so this gives it an address and a route. The connection never leaves the Mac.
#[test]
#[ignore = "takes over the network"]
fn covers_ipv6() {
    let _network = DeadNetwork::new();
    let doorman = Doorman::start("block /usr/bin/curl 2001:db8:1::1");
    let result = curl(&["http://[2001:db8:1::1]/"]);
    let refuses_quic = refuses_quic("[2001:db8:1::1]:443");
    doorman.expect("block /usr/bin/curl [2001:db8:1::1]:80");
    assert!(result.contains("reset"), "{result}");
    assert!(refuses_quic);
}

/// An app hears that it is connected before Doorman is. So it stays at an address that doesn't answer.
#[test]
#[ignore = "takes over the network"]
fn finds_the_address_of_a_host_that_answers() {
    let _network = DeadNetwork::new();
    let doorman = Doorman::start("allow * *");
    let page = |dead: &str, alive: SocketAddr| {
        let _host = TwoAddresses::new("two.example.com", [dead, &alive.ip().to_string()]);
        let wanted = format!("two.example.com:{}:{dead}", alive.port());
        curl(&["--resolve", &wanted, &format!("http://two.example.com:{}/", alive.port())])
    };

    let server = TcpListener::bind("[2001:db8::5]:0").unwrap();
    let alive = server.local_addr().unwrap();
    thread::spawn(move || {
        let (mut app, _) = server.accept().unwrap();
        let _ = app.read(&mut [0; 1000]);
        app.write_all(b"HTTP/1.0 200 OK\r\n\r\nIPv6 works").unwrap();
    });
    let result = page("192.0.2.1", alive);
    assert!(result.contains("IPv6 works"), "without IPv4: {result}");

    let alive = "example.com:80".to_socket_addrs().unwrap().find(SocketAddr::is_ipv4).unwrap();
    let result = page("2001:db8:1::1", alive);
    assert!(!result.contains("curl: ("), "without IPv6: {result}");
    doorman.expect(&format!("two.example.com:80 answers at {}, not at 2001:db8:1::1", alive.ip()));
}

#[test]
#[ignore = "takes over the network"]
fn a_large_download_arrives_intact_and_is_counted() {
    let _doorman = Doorman::start("");
    let url = "https://static.rust-lang.org/dist/rust-std-1.90.0-x86_64-apple-darwin.tar.xz";
    let file = "/var/run/doorman-test.download";
    let used_before = data_used_by_curl();
    transfer(&["--output", file, url]);
    let (size, used) = (fs::metadata(file).unwrap().len(), data_used_by_curl() - used_before);
    assert!((size..size + size / 50).contains(&used), "counted {used} bytes for a file with {size}"); // encryption adds some
    let expected = curl(&[&format!("{url}.sha256")]);
    let actual = run("/usr/bin/shasum", &["-a", "256", file]);
    fs::remove_file(file).unwrap();
    assert_eq!(actual.split(' ').next(), expected.split(' ').next());
}

/// A network card that splits the data itself is handed up to 64 KB at once, more than pf can redirect.
#[test]
#[ignore = "takes over the network"]
fn a_large_upload_goes_through() {
    let _doorman = Doorman::start("");
    let file = "/var/run/doorman-test.upload";
    fs::write(file, vec![7; 30_000_000]).unwrap();
    let data = format!("@{file}");
    let result = transfer(&["--data-binary", &data, "--output", "/dev/null", "https://speed.cloudflare.com/__up"]);
    fs::remove_file(file).unwrap();
    assert!(result.starts_with("200, 30000000 bytes up"), "{result}");
}

/// On Windows, small packets between Doorman and the apps once kept downloads below 1 Gbit/s. GitHub's Intel Macs get 500 to
/// 1,200 Mbit/s with Doorman, and up to 1,900 without it.
#[test]
#[ignore = "takes over the network"]
fn a_fast_download_stays_fast() {
    // Of GitHub's own, and near its Macs.
    const TWO_GIGABYTES: &str =
        "https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.23.3/codeql-bundle.tar.gz";
    let megabits = || {
        let part = ["--location", "--max-time", "25", "--range", "0-499999999", "--output", "/dev/null"];
        let speed = curl(&[&part[..], &["--write-out", "%{speed_download}", TWO_GIGABYTES]].concat());
        speed.trim().parse::<f64>().unwrap() * 8.0 / 1e6
    };
    let usual = || {
        let mut speeds = [megabits(), megabits(), megabits()];
        speeds.sort_by(f64::total_cmp);
        speeds[1]
    };
    let without = usual();
    let doorman = Doorman::start("");
    let with = usual();
    run("/bin/ps", &["-o", "time=", "-p", &doorman.process.id().to_string()]); // its work for these three downloads
    eprintln!("a large download has {with:.0} Mbit/s, and {without:.0} without Doorman");
    const ENOUGH: f64 = 300.0; // for most lines at home
    assert!(with > (without * 0.5).min(ENOUGH), "{with} {without}"); // the network isn't always as fast
}

/// Gives curl a minute, and returns how much it moved and how fast.
fn transfer(arguments: &[&str]) -> String {
    let report =
        "%{http_code}, %{size_upload} bytes up at %{speed_upload}/s, %{size_download} down at %{speed_download}/s";
    curl(&[&["--max-time", "60", "--write-out", report], arguments].concat())
}

#[test]
#[ignore = "takes over the network"]
fn puts_the_network_back_when_it_stops() {
    let before = network_settings();
    let doorman = Doorman::start("block /usr/bin/curl *");
    assert!(anchor().contains("route-to"));
    assert!(!loads_with_curl("https://example.com"));
    drop(doorman);
    assert_eq!(anchor(), "");
    assert_eq!(network_settings(), before);
    assert_loads("https://example.com");
}

/// Doorman's packet filter rules.
fn anchor() -> String {
    let rules = |kind| Command::new("/sbin/pfctl").args(["-a", "com.apple/doorman", "-s", kind]).output().unwrap();
    ["nat", "rules"].map(|kind| String::from_utf8(rules(kind).stdout).unwrap()).concat()
}

/// Whether the packet filter is on, and the settings of the kernel that Doorman may change.
fn network_settings() -> (bool, String) {
    let filter_is_on = run("/sbin/pfctl", &["-s", "info"]).contains("Status: Enabled");
    (filter_is_on, run("/usr/sbin/sysctl", &["net.inet.tcp.tso", "net.inet6.ip6.check_interface"]))
}

/// Then apps connect directly, as if it weren't there.
#[test]
#[ignore = "takes over the network"]
fn someone_can_switch_it_off_and_on() {
    let before = network_settings();
    let firewall = Doorman::start("block /usr/bin/curl *");
    assert!(!loads_with_curl("https://example.com"));
    assert!(doorman(&["off"]).status().unwrap().success());
    firewall.expect("off");
    wait_until(|| anchor().is_empty() && network_settings() == before);
    assert_loads("https://example.com");
    assert!(doorman(&["on"]).status().unwrap().success());
    firewall.expect("on");
    wait_until(|| !loads_with_curl("https://example.com"));
}

/// VPN apps and the firewall in System Settings use pf too.
#[test]
#[ignore = "takes over the network"]
fn takes_over_again_after_another_program_resets_pf() {
    let doorman = Doorman::start("block /usr/bin/curl *");
    run("/sbin/pfctl", &["-d"]);
    run("/sbin/pfctl", &["-F", "all"]);
    doorman.expect("another program has reset the packet filter");
    wait_until(|| !loads_with_curl("https://example.com"));
}

#[test]
#[ignore = "takes over the network"]
fn runs_only_once() {
    let _doorman = Doorman::start("");
    let second = doorman(&["run"]).output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
}
