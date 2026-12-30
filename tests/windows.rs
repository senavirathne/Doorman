//! Real apps, real sites and the real network of Windows, as `macos.rs` does it on a Mac. These tests need an administrator, the
//! internet, and `wintun.dll` next to `doorman.exe`. They take over the network of the PC while they run, so they only run when
//! asked for:
//!
//!   cargo test --test windows -- --ignored --test-threads 1

#![cfg(windows)]

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::iter;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::ptr;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use doorman::{
    ACTIVITY_SOCKET, Activity, AppPath, BlocklistStatus, Days, Log, LoggedConnection, PlaceUse, Router, Signer, Site,
    StrictMode, Unverified,
};
use doorman_network::windows::filter::{Condition, Direction, Filters, Verdict};
use doorman_network::windows::{Essential, Rights, Token, interfaces, open_again, wide};
use sha2::{Digest, Sha256};
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::task::spawn_blocking;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, ImpersonateLoggedOnUser, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LUA_TOKEN,
    LogonUserW, RevertToSelf, SECURITY_ATTRIBUTES, TOKEN_ALL_ACCESS,
};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, GetCurrentProcess, GetProcessTimes, OpenProcessToken,
};

const CURL: &str = r"C:\Windows\System32\curl.exe";
const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
/// Almost a megabyte.
const LARGE_FILE: &str = "https://static.rust-lang.org/dist/channel-rust-1.90.0.toml";
static PAGE: [u8; 1_000_000] = [b'x'; 1_000_000];

/// The firewall, running until the end of a test.
struct Doorman {
    process: Child,
    has_ended: bool,
    log: Receiver<String>,
    _end: Sender<()>,
}

impl Doorman {
    /// `allow * *` keeps the rest of the PC online, including the agent that runs these tests.
    fn start(rules: &str) -> Self {
        fs::write(rules_file(), format!("allow * *\n{rules}\n")).unwrap();
        let mut command = doorman(&["run"]);
        let mut process = command.creation_flags(CREATE_NEW_PROCESS_GROUP).stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, log) = channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                eprintln!("doorman: {line}");
                let _ = sender.send(line);
            }
        });
        let end = end_later(format!("PID eq {}", process.id()));
        let doorman = Self { process, has_ended: false, log, _end: end };
        doorman.expect("started");
        doorman
    }

    /// How long processors have worked for it since its start.
    fn processor_time(&self) -> Duration {
        const NEVER: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let [mut start, mut end, mut kernel, mut user] = [NEVER; 4];
        // SAFETY: the handle is open, and Windows fills the times.
        unsafe { GetProcessTimes(self.process.as_raw_handle(), &mut start, &mut end, &mut kernel, &mut user) };
        let ticks = |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Duration::from_nanos(100 * (ticks(kernel) + ticks(user)))
    }

    /// Waits until it ends by itself.
    fn wait_for_end(&mut self) -> ExitStatus {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                self.has_ended = true;
                return status;
            }
            assert!(Instant::now() < end, "it doesn't end");
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Ends it from outside, as a crash does.
    fn crash(mut self) {
        self.process.kill().unwrap();
        self.wait_for_end();
    }

    /// Waits for a line in the log, skipping the ones about other apps.
    fn expect(&self, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let next_line = || self.log.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok();
        let is_there = iter::from_fn(next_line).any(|line| line.eq_ignore_ascii_case(expected));
        assert!(is_there, "no {expected:?} in the log");
    }
}

impl Drop for Doorman {
    /// Stops it as someone in a terminal does, so it puts the network back.
    fn drop(&mut self) {
        if self.has_ended {
            let _ = fs::remove_file(rules_file());
            return;
        }
        // SAFETY: this only sends a signal.
        let is_sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.process.id()) } != 0;
        let end = Instant::now() + Duration::from_secs(20);
        while is_sent && Instant::now() < end && self.process.try_wait().unwrap().is_none() {
            thread::sleep(Duration::from_millis(50));
        }
        let has_ended = self.process.try_wait().unwrap().is_some_and(|status| status.success());
        let _ = self.process.kill();
        let _ = fs::remove_file(rules_file());
        assert!(has_ended || thread::panicking(), "it doesn't end as it should");
    }
}

fn rules_file() -> PathBuf {
    env::temp_dir().join("doorman-test.rules")
}

fn doorman(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doorman"));
    command.arg("--rules").arg(rules_file()).args(arguments);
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
    run(CURL, &[&["--silent", "--show-error", "--max-time", "15"], arguments].concat())
}

fn loads_with_curl(url: &str) -> bool {
    !curl(&["--output", "NUL", url]).contains("curl: (") // how its error messages start
}

fn assert_loads(url: &str) {
    assert!(loads_with_curl(url), "{url}");
}

fn powershell(command: &str) -> String {
    run(POWERSHELL, &["-NoProfile", "-Command", &format!("$ProgressPreference = 'SilentlyContinue'; {command}")])
}

/// PowerShell uses .NET, as many apps for Windows do.
fn loads_with_dotnet(url: &str) -> bool {
    powershell(&format!("(Invoke-WebRequest -UseBasicParsing -TimeoutSec 15 {url}).StatusCode")).trim() == "200"
}

/// Asks for a page from this test's own process.
fn request(address: &str) -> io::Result<usize> {
    let mut server = TcpStream::connect(address)?;
    server.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
    server.read(&mut [0; 100])
}

/// The path of this test's own process.
fn this_program() -> String {
    env::current_exe().unwrap().display().to_string()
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

/// Ends a firewall that hangs, until somebody drops the result. Otherwise nobody could reach this PC anymore, so nobody would
/// learn why.
fn end_later(process: String) -> Sender<()> {
    const LONGEST_TEST: Duration = Duration::from_secs(150);
    let (is_over, over) = channel();
    thread::spawn(move || {
        if over.recv_timeout(LONGEST_TEST) == Err(RecvTimeoutError::Timeout) {
            eprintln!("Doorman hangs, so the test ends it");
            run("taskkill.exe", &["/F", "/FI", &process]);
        }
    });
    is_over
}

#[track_caller]
fn wait_until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !condition() {
        assert!(Instant::now() < deadline, "still waiting after 15 seconds");
        thread::sleep(Duration::from_millis(200));
    }
}

/// The routes, the adapters and the DNS servers of this PC.
fn network_settings() -> String {
    let servers =
        powershell("Get-DnsClientServerAddress | Format-Table InterfaceAlias, AddressFamily, ServerAddresses");
    [run("route.exe", &["print"]), servers].concat()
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

/// This PC's address on the local network.
fn own_address() -> IpAddr {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("1.1.1.1:53").unwrap();
    socket.local_addr().unwrap().ip()
}

/// An IPv6 network at the adapter that leads to the internet, where this PC has the address 2001:db8::5. Nothing at
/// 2001:db8:1::/48 answers.
struct DeadNetwork;

impl DeadNetwork {
    fn new() -> Self {
        powershell(
            "$to = (Find-NetRoute -RemoteIPAddress 1.1.1.1)[0].InterfaceIndex; \
             New-NetIPAddress -InterfaceIndex $to -IPAddress 2001:db8::5 -PrefixLength 64 | Out-Null; \
             New-NetRoute -InterfaceIndex $to -DestinationPrefix 2001:db8:1::/48 -NextHop 2001:db8::1 | Out-Null",
        );
        // Windows doesn't use the address until it knows that no other device has it.
        wait_until(|| TcpListener::bind("[2001:db8::5]:0").is_ok());
        Self
    }
}

impl Drop for DeadNetwork {
    fn drop(&mut self) {
        powershell(
            "Remove-NetRoute -DestinationPrefix 2001:db8:1::/48 -Confirm:$false; \
             Remove-NetIPAddress -IPAddress 2001:db8::5 -Confirm:$false",
        );
    }
}

/// Gives a host two addresses. This has what the file `hosts` contained before.
struct TwoAddresses(String);

impl TwoAddresses {
    const HOSTS: &str = r"C:\Windows\System32\drivers\etc\hosts";

    fn new(host: &str, addresses: [&str; 2]) -> Self {
        let before = fs::read_to_string(Self::HOSTS).unwrap_or_default();
        let lines = format!("{before}\r\n{} {host}\r\n{} {host}\r\n", addresses[0], addresses[1]);
        fs::write(Self::HOSTS, lines).unwrap();
        let has_all = |found: Vec<SocketAddr>| {
            addresses.iter().all(|wanted| found.iter().any(|address| address.ip().to_string() == *wanted))
        };
        wait_until(|| (host, 80).to_socket_addrs().is_ok_and(|found| has_all(found.collect())));
        Self(before)
    }
}

impl Drop for TwoAddresses {
    fn drop(&mut self) {
        fs::write(Self::HOSTS, &self.0).unwrap();
    }
}

#[test]
#[ignore = "takes over the network"]
fn blocks_one_app_and_leaves_the_others_alone() {
    let doorman = Doorman::start(&format!("block {CURL} example.com"));
    assert!(!loads_with_curl("https://example.com"));
    doorman.expect(&format!("block {CURL} example.com:443"));
    assert_loads("https://www.iana.org");
    doorman.expect(&format!("allow {CURL} www.iana.org:443"));
    assert!(loads_with_dotnet("https://example.com"));
    doorman.expect(&format!("allow {POWERSHELL} example.com:443"));
}

#[test]
#[ignore = "takes over the network"]
fn shows_the_latest_connections() {
    let _doorman = Doorman::start(&format!("block {CURL} *"));
    assert!(!loads_with_curl("http://example.com/page?secret"));
    let activity = Activity::read(ACTIVITY_SOCKET).unwrap();
    let recent: Vec<String> = activity.recent.iter().map(|recent| recent.rule.to_string()).collect();
    assert!(recent.contains(&format!("block {CURL} example.com:80")), "{recent:?}");
    let log: Vec<LoggedConnection> = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap().collect();
    let last = log.iter().rfind(|connection| connection.program.as_str().eq_ignore_ascii_case(CURL)).unwrap();
    assert_eq!(last.url().as_deref(), Some("http://example.com/page"));
    assert!(last.started_by.starts_with(&this_program()), "{last}");
}

/// Windows starts the programs of an administrator without their rights, such as Doorman's menu.
#[test]
#[ignore = "takes over the network"]
fn an_administrator_sees_the_connections_without_rights() {
    let _doorman = Doorman::start("");
    assert_loads("https://example.com");
    let activity = as_user(without_rights(), || Activity::read(ACTIVITY_SOCKET)).unwrap();
    assert!(!activity.recent.is_empty());
}

/// Such as the child of an administrator, with an account of their own. A program can leave out what Doorman's own programs check
/// before they ask.
#[test]
#[ignore = "takes over the network"]
fn nobody_else_sees_them() {
    const READ_AND_WRITE: u32 = 0x12_019b; // as Doorman's programs do
    let _doorman = Doorman::start("");
    assert_loads("https://example.com");
    let child = Account::new("doorman-child");
    let answer = as_user(child.token(), || {
        let pipe = format!(r"\\.\pipe\{ACTIVITY_SOCKET}");
        let mut firewall = fs::File::options().access_mode(READ_AND_WRITE).open(pipe).unwrap();
        writeln!(firewall, "activity").unwrap();
        let mut answer = String::new();
        let _ = firewall.read_to_string(&mut answer); // Windows calls this end a broken pipe, or no error
        answer
    });
    assert_eq!(answer, "");
}

/// A program can take the name while Doorman doesn't run. It must not get to know what people want to change, or show them
/// something else than what is true.
#[tokio::test]
#[ignore = "takes a name that the other tests need"]
async fn nobody_else_can_play_doorman() {
    let this_user = Token::own().unwrap().user().unwrap();
    let rights = Rights::of(&format!("O:{this_user}D:(A;;GA;;;WD)")).unwrap();
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.descriptor(),
        bInheritHandle: 0,
    };
    let name = format!(r"\\.\pipe\{ACTIVITY_SOCKET}");
    // SAFETY: Windows only reads the rights, which outlive the call.
    let _pipe = unsafe {
        ServerOptions::new().create_with_security_attributes_raw(name, (&raw mut attributes).cast()).unwrap()
    };
    let problem = spawn_blocking(|| Activity::read(ACTIVITY_SOCKET)).await.unwrap().unwrap_err();
    assert_eq!(problem.to_string(), "another program has taken Doorman’s place");
}

/// Does something with the rights of somebody else, and closes their token.
fn as_user<T>(token: HANDLE, work: impl FnOnce() -> T) -> T {
    // SAFETY: the token is open, and has no other owner. The thread has its own rights again afterwards.
    unsafe {
        assert_ne!(ImpersonateLoggedOnUser(token), 0, "{}", io::Error::last_os_error());
        let result = work();
        assert_ne!(RevertToSelf(), 0);
        CloseHandle(token);
        result
    }
}

/// What the programs of this user have that weren't started as an administrator.
fn without_rights() -> HANDLE {
    let (mut own, mut token) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: Windows hands over two tokens, and gets back the first.
    unsafe {
        assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own), 0);
        let (groups, rights) = (ptr::null(), ptr::null());
        let result = CreateRestrictedToken(own, LUA_TOKEN, 0, groups, 0, rights, 0, groups, &mut token);
        assert_ne!(result, 0, "{}", io::Error::last_os_error());
        CloseHandle(own);
    }
    token
}

/// A user of this PC who isn't an administrator, until the end of a test.
struct Account(&'static str);

impl Account {
    const PASSWORD: &str = "For-Tests-1"; // net.exe asks whether someone wants more than 14 letters

    fn new(name: &'static str) -> Self {
        run("net.exe", &["user", name, Self::PASSWORD, "/add"]);
        Self(name)
    }

    fn token(&self) -> HANDLE {
        let [name, here, password] = [self.0, ".", Self::PASSWORD].map(wide);
        let (kind, provider, mut token) = (LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, ptr::null_mut());
        // SAFETY: the texts end with a 0, and Windows hands over a token.
        let result = unsafe { LogonUserW(name.as_ptr(), here.as_ptr(), password.as_ptr(), kind, provider, &mut token) };
        assert_ne!(result, 0, "{}", io::Error::last_os_error());
        token
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        run("net.exe", &["user", self.0, "/delete"]);
    }
}

/// This explains a connection that nobody expects.
#[test]
#[ignore = "takes over the network"]
fn logs_the_script_behind_a_connection() {
    let _doorman = Doorman::start("");
    let file = env::temp_dir().join("doorman test.ps1");
    fs::write(&file, format!("& {CURL} --silent --output NUL 'http://example.com/page?secret'\n")).unwrap();
    let script = file.display().to_string();
    run(POWERSHELL, &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script]);
    fs::remove_file(file).unwrap();
    let log: Vec<LoggedConnection> = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap().collect();
    let last = log.iter().rfind(|connection| connection.program.as_str().eq_ignore_ascii_case(CURL)).unwrap();
    let expected = format!("{script} ({POWERSHELL}) < {}", this_program());
    assert!(last.started_by.to_lowercase().starts_with(&expected.to_lowercase()), "{last}, not {expected}");
    assert!(last.sent > 50 && last.received > 100, "{last}");
}

/// Many of Windows' own services share one program, so the log has their names too. Whenever a network comes, one of them looks
/// whether it works.
#[test]
#[ignore = "takes over the network"]
fn says_which_service_has_connected() {
    let _doorman = Doorman::start("");
    let is_named = |connection: LoggedConnection| {
        connection.program.name().eq_ignore_ascii_case("svchost") && connection.started_by.starts_with("service ")
    };
    wait_until(|| Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap().any(is_named));
}

/// A system within this PC that loads a page. Windows passes on what comes from there, so no program has the connection.
type Guest = &'static [&'static str];

const CONTAINER: Guest = &[
    "docker.exe",
    "run",
    "--rm",
    "mcr.microsoft.com/windows/nanoserver:ltsc2025",
    "curl.exe",
    "--silent",
    "--show-error",
    "--max-time",
    "15",
    "https://example.com",
];
const LINUX: Guest = &["wsl.exe", "-d", "alpine", "wget", "-T", "15", "-q", "-O", "-", "http://example.com"];

fn loads(guest: &Guest) -> bool {
    let output = Command::new(guest[0]).args(&guest[1..]).output();
    let text = output.map(|output| [output.stdout, output.stderr].concat());
    let text = text.map_or_else(|error| error.to_string(), |text| String::from_utf8_lossy(&text).into_owned());
    eprintln!("{}: {:.200}", guest.join(" "), text.trim());
    text.contains("Example Domain")
}

/// Those that this PC has.
fn guests() -> Vec<Guest> {
    [CONTAINER, LINUX].into_iter().filter(loads).collect()
}

#[test]
#[ignore = "takes over the network"]
fn containers_and_linux_get_through() {
    let theirs = || {
        let log = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap();
        log.filter(|it| it.program.name() == "winnat.sys" && it.started_by == "a virtual machine, a container or WSL")
            .count()
    };
    let guests = guests();
    let _doorman = Doorman::start("");
    for guest in guests {
        let before = theirs();
        assert!(loads(&guest) && theirs() > before);
    }
}

/// Then nothing gets past Doorman, whoever sends it.
#[test]
#[ignore = "takes over the network"]
fn in_strict_mode_nothing_connects_after_a_crash() {
    let (_open, guests) = (OpenAgain, guests());
    for is_strict in [true, false] {
        let doorman = Doorman::start("");
        if is_strict {
            assert!(self::doorman(&["strict", "on"]).status().unwrap().success());
            doorman.expect("network\tstrict mode: true");
        } else {
            assert!(StrictMode::is_on(&rules_file()), "it stays, also after a crash");
            assert!(self::doorman(&["strict", "off"]).status().unwrap().success());
            doorman.expect("network\tstrict mode: false");
        }
        assert!(loads_with_curl("https://example.com") && guests.iter().all(loads), "while it runs");
        doorman.crash();
        if !is_strict {
            wait_until(|| request("1.1.1.1:80").is_ok()); // Windows needs a moment to remove the adapter
        }
        let others: Vec<bool> = guests.iter().map(loads).collect();
        assert_eq!(others, vec![!is_strict; guests.len()], "{guests:?}");
        assert_eq!(request("1.1.1.1:80").is_ok(), !is_strict, "it stays like that");
        let said = self::doorman(&["status"]).output().unwrap().stdout;
        let expected =
            if is_strict { "So nothing can connect until it runs again." } else { "so every app can connect." };
        assert!(String::from_utf8_lossy(&said).contains(expected), "{}", String::from_utf8_lossy(&said));
    }
}

/// Lets everything connect again at the end, whatever happens in a test of the strict mode.
struct OpenAgain;

impl Drop for OpenAgain {
    fn drop(&mut self) {
        let _ = StrictMode::turn(&rules_file(), false);
        open_again().unwrap();
    }
}

/// Many apps show a page with a part of Edge that they all share. What that does counts for the app that has started it.
#[test]
#[ignore = "takes over the network"]
fn a_web_view_counts_as_its_app() {
    let (program, folder) = (this_program(), env::temp_dir().join("doorman web view"));
    let web_view = folder.join("msedgewebview2.exe");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(CURL, &web_view).unwrap();
    let doorman = Doorman::start(&format!("block {program} example.com"));
    let loads = |address: &str| {
        let words = ["--silent", "--max-time", "15", "--output", "NUL", address];
        Command::new(&web_view).args(words).status().unwrap().success()
    };
    assert!(!loads("https://example.com") && loads("https://example.org"));
    doorman.expect(&format!("block {program} example.com:443"));
    doorman.expect(&format!("allow {program} example.org:443"));

    // A call in the same network goes past Doorman.
    let phone = Phone::new();
    assert!(self::doorman(&["block", &program, &phone.0]).status().unwrap().success());
    let _call = Helper::start(web_view.to_str().unwrap(), &["--max-time", "8", &format!("tftp://{}/call", phone.0)]);
    doorman.expect(&format!("block {program} {}:69", phone.0));
}

/// By its router. So a profile can be for it, and Doorman uses it there by itself.
#[test]
#[ignore = "takes over the network"]
fn uses_a_profile_on_its_network() {
    let _profiles = Profile;
    let firewall = Doorman::start("");
    assert!(!Router::read(ACTIVITY_SOCKET).unwrap().is_empty());
    for command in [
        &["add-profile", "Office", "block-list"][..],
        &["block", CURL, "example.com", "--profile", "Office"],
        &["add-network", "Office", "Work"],
    ] {
        assert!(doorman(command).status().unwrap().success(), "{command:?}");
    }
    firewall.expect("uses the profile Office from now on");
    assert!(!loads_with_curl("https://example.com"));
    assert!(loads_with_dotnet("https://example.com"));
}

/// Otherwise the rest would go on, and nobody would get anywhere.
#[test]
fn ends_at_once_if_a_part_fails_that_it_needs() {
    if env::var_os("FAILS").is_some() {
        thread::spawn(|| {
            let _essential = Essential;
            panic!("for a test");
        });
        return thread::sleep(Duration::from_secs(20));
    }
    let start = Instant::now();
    let mut this = Command::new(this_program());
    this.args(["--exact", "ends_at_once_if_a_part_fails_that_it_needs"]).env("FAILS", "yes");
    assert!(!this.output().unwrap().status.success() && start.elapsed() < Duration::from_secs(5));
}

/// Somebody can switch it off in Windows' settings. Without it, nobody gets to Doorman.
#[test]
#[ignore = "takes over the network"]
fn ends_if_its_adapter_goes() {
    let mut doorman = Doorman::start("");
    powershell("Disable-NetAdapter -Name Doorman -Confirm:$false");
    assert!(!doorman.wait_for_end().success());
    doorman.expect("can't go on: somebody has switched off Doorman's network adapter");
    assert_loads("https://example.com");
    drop(doorman);
    drop(Doorman::start("")); // Windows remembers that the adapter is off
}

/// Otherwise an app could wait for its answer forever.
#[test]
#[ignore = "takes over the network"]
fn apps_hear_it_when_doorman_ends() {
    for is_killed in [false, true] {
        let mut doorman = Doorman::start("");
        let mut waiting = TcpStream::connect("1.1.1.1:80").unwrap();
        waiting.write_all(b"GET / HTTP/1.1\r\n").unwrap(); // the server waits for the rest
        waiting.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        thread::sleep(Duration::from_secs(1));
        if is_killed {
            doorman.process.kill().unwrap();
            doorman.wait_for_end();
        }
        drop(doorman);
        assert_eq!(waiting.read(&mut [0]).unwrap_err().kind(), ErrorKind::ConnectionAborted);
    }
}

/// Such as a torrent program at its start: it tries hundreds of others, and most of them never answer.
#[test]
#[ignore = "takes over the network"]
fn servers_that_never_answer_keep_nobody_waiting() {
    const NOBODY: &str = "203.0.113.7"; // an address for examples
    let _doorman = Doorman::start("");
    let waiting: Vec<TcpStream> = (20_000..20_700)
        .map(|port: u16| {
            let mut connection = TcpStream::connect((NOBODY, port)).unwrap();
            connection.write_all(b"hello").unwrap();
            connection
        })
        .collect();
    thread::sleep(Duration::from_secs(1));
    let start = Instant::now();
    request("1.1.1.1:80").unwrap();
    let time = start.elapsed();
    let still_waits = |mut connection: &TcpStream| {
        connection.set_nonblocking(true).unwrap();
        connection.read(&mut [0]).is_err_and(|error| error.kind() == ErrorKind::WouldBlock)
    };
    let count = waiting.iter().filter(|connection| still_waits(connection)).count();
    eprintln!("while {count} wait, a page takes {} ms", time.as_millis());
    assert!(count > 600 && time < Duration::from_secs(1));
}

/// As someone feels it: how long a small page of a server nearby takes, and what Doorman uses while nothing happens. The rules
/// are the ones that make the most work.
#[test]
#[ignore = "takes over the network"]
fn is_fast_and_uses_little() {
    const PAGES: usize = 300;
    let measure = || {
        let mut times: Vec<f64> = iter::repeat_with(|| {
            let start = Instant::now();
            request("1.1.1.1:80").map(|_| start.elapsed().as_secs_f64() * 1000.0)
        })
        .take(PAGES)
        .map(Result::unwrap)
        .collect();
        times.sort_by(f64::total_cmp);
        [times[PAGES / 2], times[PAGES * 95 / 100]]
    };
    let without = measure();
    let doorman =
        Doorman::start(&format!("block {CURL} *\nblock C:\\Program Files\\Nothing *\nblock * ads*.example.com"));
    thread::sleep(Duration::from_secs(2));
    let with = measure();
    thread::sleep(Duration::from_secs(3));
    let cores = thread::available_parallelism().unwrap().get() as f64;
    let share = || {
        let (start, before) = (Instant::now(), doorman.processor_time());
        thread::sleep(Duration::from_secs(10));
        (doorman.processor_time() - before).as_secs_f64() / start.elapsed().as_secs_f64() / cores * 100.0
    };
    let shares = [share(), share(), share()];
    eprintln!("a page takes {with:.1?} ms (half of them, and 95 % of them), {without:.1?} ms without Doorman");
    eprintln!("Doorman uses {shares:.2?} % of the {cores} cores while little happens");
    assert!(with[0] < without[0] + 10.0 && with[1] < without[1] + 20.0, "{with:?} {without:?}");
    // Now and then, Windows does something by itself, such as downloading an update. That isn't idle.
    let idle = shares.into_iter().fold(f64::INFINITY, f64::min);
    assert!(idle < 0.5, "{shares:?}");
}

/// A real network card hands over much at once, which the simulated line of the other measurements doesn't. With small packets
/// between apps and Doorman, GitHub's machines got 0.7 (Intel/AMD) and 1.6 Gbit/s (ARM), and 3 and 4 without Doorman.
#[test]
#[ignore = "takes over the network"]
fn is_fast_with_a_real_download() {
    // Of GitHub's own, and near its machines.
    const TWO_GIGABYTES: &str =
        "https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.23.3/codeql-bundle.tar.gz";
    let gigabits = || {
        let first_gigabyte = ["--location", "--max-time", "30", "--range", "0-999999999", "--output", "NUL"];
        let speed = curl(&[&first_gigabyte[..], &["--write-out", "%{speed_download}", TWO_GIGABYTES]].concat());
        speed.trim().parse::<f64>().unwrap() * 8.0 / 1e9
    };
    let usual = || {
        let mut speeds = [gigabits(), gigabits(), gigabits()];
        speeds.sort_by(f64::total_cmp);
        speeds[1]
    };
    let without = usual();
    let doorman = Doorman::start("");
    let before = doorman.processor_time();
    let with = usual();
    let seconds = (doorman.processor_time() - before).as_secs_f64() / 3.0;
    eprintln!("a large download has {with:.1} Gbit/s, and {without:.1} without Doorman");
    eprintln!("Doorman works {seconds:.1} s for each gigabyte");
    assert!(with > without * 0.5, "{with} {without}"); // the network isn't always as fast
}

/// The profiles of a test, which go with it.
struct Profile;

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(rules_file().with_extension("profiles"));
    }
}

#[test]
#[ignore = "takes over the network"]
fn a_rule_ends_when_its_app_quits() {
    const PING: &str = r"C:\Windows\System32\PING.EXE";
    let _doorman = Doorman::start("");
    let mut ping = Command::new(PING).args(["-n", "5", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
    assert!(doorman(&["block", PING, "until", "quit"]).status().unwrap().success());
    let has_rule = || fs::read_to_string(rules_file()).unwrap().contains("until quit");
    thread::sleep(Duration::from_secs(2));
    assert!(has_rule());
    ping.wait().unwrap();
    wait_until(|| !has_rule());
}

#[test]
#[ignore = "takes over the network"]
fn an_app_stops_at_its_data_limit() {
    let _doorman = Doorman::start("");
    assert!(doorman(&["limit", "Default", CURL, "1", "MB", "for", "1", "h"]).status().unwrap().success());
    assert_loads("https://example.com");
    curl(&["--output", "NUL", LARGE_FILE]);
    curl(&["--output", "NUL", LARGE_FILE]);
    wait_until(|| !loads_with_curl("https://example.com"));
    assert!(loads_with_dotnet("https://example.com"), "the others go on");
}

/// Most of Windows' own programs are signed together, in a catalog.
#[test]
#[ignore = "takes over the network"]
fn knows_who_has_signed_a_program() {
    let _doorman = Doorman::start("");
    assert_loads("http://example.com");
    assert!(loads_with_dotnet("http://example.com"));
    request("1.1.1.1:80").unwrap();
    let log: Vec<LoggedConnection> = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap().collect();
    let signer = |program: &str| {
        let last = log.iter().rfind(|connection| connection.program.as_str().eq_ignore_ascii_case(program)).unwrap();
        last.signer.clone().unwrap()
    };
    let microsoft = signer(CURL);
    assert!(matches!(&microsoft, Signer::Developer { name, .. } if name == "Microsoft Corporation"), "{microsoft}");
    assert_eq!(signer(POWERSHELL), microsoft);
    assert_eq!(signer(&this_program()), Unverified::Unsigned.into());
}

fn data_used_by_curl() -> u64 {
    thread::sleep(Duration::from_millis(1500)); // until the last second is added
    let data = Activity::read(ACTIVITY_SOCKET).unwrap().data;
    data.iter().find(|data| data.app.as_str().eq_ignore_ascii_case(CURL)).map_or(0, |data| data.today)
}

/// The site offers HTTP/3 too. Without Doorman, the app would wait for its address for a while.
#[test]
#[ignore = "takes over the network"]
fn a_blocked_app_gives_up_at_once() {
    let _doorman = Doorman::start(&format!("block {CURL} *"));
    let start = Instant::now();
    assert!(!loads_with_curl("https://example.com"));
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[test]
#[ignore = "takes over the network"]
fn tells_ports_and_addresses_apart() {
    let _doorman = Doorman::start(&format!("block {CURL} example.com:80\nblock {CURL} 1.1.1.1"));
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
    assert!(doorman(&["block", CURL]).status().unwrap().success());
    assert!(!loads_with_curl("https://example.com"));
    assert!(doorman(&["remove", CURL]).status().unwrap().success());
    assert_loads("https://example.com");
}

/// Apps then use TCP, where Doorman can see them.
#[test]
#[ignore = "takes over the network"]
fn refuses_quic_and_no_other_udp() {
    let _doorman = Doorman::start("");
    assert!(refuses_quic("1.1.1.1:443"));
    let answer = run("nslookup.exe", &["-type=A", "example.com", "1.1.1.1"]);
    assert!(answer.matches("Address").count() >= 2, "the server's and the site's: {answer}");
}

/// With 28 bytes for the headers of each packet, as on a Mac.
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

/// Some phones begin a call with one that is too large for a packet of the internet. On its way there, it gets split, but
/// Doorman has to see it whole.
#[test]
#[ignore = "takes over the network"]
fn a_large_packet_of_an_app_gets_through() {
    let _doorman = Doorman::start("");
    let app: AppPath = this_program().parse().unwrap();
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.send_to(&[7; 4000], "203.0.113.8:5060").unwrap(); // nobody has this address
    wait_until(|| {
        let activity = Activity::read(ACTIVITY_SOCKET).unwrap();
        activity.places.iter().any(|place| place.data.app == app && place.data.today >= 4028)
    });
}

/// It answers everybody.
const TIME_SERVER: &str = "162.159.200.123:123";

/// One end of a call. A server for the time can be the other one.
struct Call(UdpSocket);

impl Call {
    fn to(address: &str) -> Self {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        socket.connect(address).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        Self(socket)
    }

    /// Whether the other end hears it, and this one its answer. A packet can get lost.
    fn goes_on(&self) -> bool {
        let question = [&[0x23][..], &[0; 47]].concat();
        (0..3).any(|_| self.0.send(&question).is_ok() && self.0.recv(&mut [0; 100]).is_ok())
    }
}

/// Browsers and apps such as WhatsApp make calls with WebRTC, which tries every address of the PC. The browser finds out under
/// which address others see it. If the app is blocked, nobody tells it.
#[test]
#[ignore = "takes over the network"]
fn calls_in_a_browser_find_their_way() {
    const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
    const PAGE: &str = "<script>
        const call = new RTCPeerConnection({ iceServers: [{ urls: ['stun:stun.cloudflare.com:3478', 'stun:stun.l.google.com:19302'] }] });
        const found = [];
        call.createDataChannel('call');
        call.onicecandidate = (event) => { if (event.candidate) found.push(event.candidate.candidate); };
        call.createOffer().then((offer) => call.setLocalDescription(offer));
        setTimeout(() => fetch('/found', { method: 'POST', body: found.join('\\n') }), 6000);
    </script>";
    let call = || {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let page = format!("http://{}/", server.local_addr().unwrap());
        let folder = env::temp_dir().join("doorman-edge");
        let user = format!("--user-data-dir={}", folder.display());
        let options =
            ["--headless=new", "--disable-gpu", "--no-first-run", "--disable-features=WebRtcHideLocalIpsWithMdns"];
        let _browser = Helper::start(EDGE, &[&options[..], &[&user, &page]].concat());
        for client in server.incoming() {
            let (mut client, mut request) = (client.unwrap(), vec![0; 65_536]);
            client.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
            let mut length = 0;
            while let Ok(more @ 1..) = client.read(&mut request[length..]) {
                length += more;
                if request[..length].starts_with(b"GET ") && request[..length].ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let body = if request.starts_with("GET / ") { PAGE } else { "" };
            let length = body.len();
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
            if request.starts_with("POST /found") {
                let found = request.split_once("\r\n\r\n").unwrap().1.to_string();
                eprintln!("Edge found:\n{found}");
                return found;
            }
        }
        unreachable!("the server never ends");
    };
    let is_seen_by_others = |found: &str| found.contains("typ srflx");
    assert!(is_seen_by_others(&call()), "without Doorman");
    let _doorman = Doorman::start("");
    assert!(is_seen_by_others(&call()));
    assert!(doorman(&["block", EDGE, "calls"]).status().unwrap().success());
    thread::sleep(Duration::from_secs(1));
    assert!(!is_seen_by_others(&call()));
}

/// An address in the network of this PC that has nobody. As if there were a phone, Windows sends what is for it.
struct Phone(String);

impl Phone {
    fn new() -> Self {
        let IpAddr::V4(own) = own_address() else { panic!("no IPv4 address") };
        let [a, b, c, last] = own.octets();
        let phone = Self(format!("{a}.{b}.{c}.{}", if last == 250 { 251 } else { 250 }));
        powershell(&format!(
            "$own = Get-NetIPAddress -IPAddress {own}; \
             New-NetNeighbor -InterfaceIndex $own.InterfaceIndex -IPAddress {} -LinkLayerAddress 02-00-00-00-00-07 \
             -State Permanent | Out-Null",
            phone.0
        ));
        phone
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        powershell(&format!("Remove-NetNeighbor -IPAddress {} -Confirm:$false", self.0));
    }
}

/// It also stops if the app opens it again. When the app may connect again, the same call goes on.
#[test]
#[ignore = "takes over the network"]
fn a_call_of_a_blocked_app_stops() {
    let phone = Phone::new();
    let doorman = Doorman::start("");
    let program = this_program();
    let change = |action: &str| assert!(self::doorman(&[action, &program]).status().unwrap().success());
    let call = Call::to(TIME_SERVER);
    assert!(call.goes_on());
    change("block");
    wait_until(|| !call.goes_on());
    doorman.expect(&format!("block {program} {TIME_SERVER}"));
    assert!(!call.goes_on(), "Doorman doesn't forget it");
    wait_until(|| !Call::to(TIME_SERVER).goes_on());
    let answer = run("nslookup.exe", &["-type=A", "example.com", "1.1.1.1"]);
    assert!(answer.matches("Address").count() >= 2, "others go on");
    change("remove");
    wait_until(|| call.goes_on());

    // Apps call a phone in the same network directly. Windows tells nobody but Doorman that a packet may not leave.
    let phone = format!("{}:37145", phone.0);
    let line = format!("block {program} {phone}");
    let say = |call: &Call| call.0.send(b"hello").unwrap();
    let is_in_log = || doorman.log.try_iter().any(|it| it.eq_ignore_ascii_case(&line));
    let call = Call::to(&phone);
    say(&call);
    change("block");
    wait_until(|| {
        say(&call);
        is_in_log()
    });
    wait_until(|| {
        say(&Call::to(&phone));
        is_in_log()
    });
    change("remove");
    wait_until(|| {
        let _before = doorman.log.try_iter().count();
        say(&Call::to(&phone));
        thread::sleep(Duration::from_secs(2)); // the news can be late
        !is_in_log()
    });
}

/// What goes to a printer or another PC at home doesn't pass Doorman on Windows, but the rules count there too.
#[test]
#[ignore = "takes over the network"]
fn rules_count_for_devices_nearby() {
    let phone = Phone::new();
    let (program, web, other) = (this_program(), format!("{}:80", phone.0), format!("{}:9100", phone.0));
    let doorman = Doorman::start(&format!("block {program} {web}"));
    let refuses = |address: &str| {
        let result = TcpStream::connect_timeout(&address.parse().unwrap(), Duration::from_secs(1));
        result.is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
    };
    wait_until(|| refuses(&web));
    doorman.expect(&format!("block {program} {web}"));
    let mut log = Log::read(ACTIVITY_SOCKET, Days::Last(1)).unwrap();
    assert!(log.any(|it| it.address.to_string() == web && it.program.as_str() == program), "with the usual name");
    assert!(!refuses(&other), "that one just doesn't answer");
    assert!(self::doorman(&["block", "*", &phone.0]).status().unwrap().success());
    wait_until(|| refuses(&other));
    assert!(self::doorman(&["allow", &program, &phone.0]).status().unwrap().success());
    wait_until(|| !refuses(&other));
    assert!(refuses(&web), "a rule with a port is more exact");
    assert!(self::doorman(&["off"]).status().unwrap().success());
    wait_until(|| !refuses(&web));
    assert!(self::doorman(&["on"]).status().unwrap().success());
}

/// The kill switch of a VPN can come first, and let nobody get to Doorman. Then Doorman can't filter sites, but the rules for
/// apps and addresses still count.
#[test]
#[ignore = "takes over the network"]
fn blocks_apps_while_others_shut_it_out() {
    Filters::forget().unwrap(); // else Doorman keeps the first place
    let others = Filters::while_running(0x7b1f_0c52_6c5e_4d1b_9a37_1f0e_52d6_4a18, u16::MAX).unwrap();
    for doorman in ["10.255.77.0/30", "fd6f:1c0a:527e:77::/126"] {
        let doorman = Condition::To(doorman.parse().unwrap());
        others.add(Verdict::Block, 1, Direction::Out, &[doorman]).unwrap();
    }
    let doorman = Doorman::start(&format!("block {CURL} *\nblock * 203.0.113.0/24"));
    let is_told = |line: &str| line.starts_with("another program shuts Doorman out.");
    assert!(iter::from_fn(|| doorman.log.recv_timeout(Duration::from_secs(20)).ok()).any(|line| is_told(&line)));
    wait_until(|| !loads_with_curl("https://example.com"));
    assert!(loads_with_dotnet("https://example.com"), "the others go on, without Doorman");
    let refused = TcpStream::connect_timeout(&"203.0.113.7:80".parse().unwrap(), Duration::from_secs(2));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::PermissionDenied);
    doorman.expect(&format!("block {} 203.0.113.7:80", this_program()));

    drop(others);
    let is_with_doorman = || {
        loads_with_dotnet("https://example.org") && {
            let recent = Activity::read(ACTIVITY_SOCKET).unwrap().recent;
            recent.iter().any(|recent| recent.rule.to_string().contains("example.org"))
        }
    };
    wait_until(is_with_doorman);
}

/// While the PC is a mobile hotspot, its network card forwards what other devices send. Then Windows ignores through which card
/// a program wants to connect. Doorman's own connections would come back to it, so it steps aside.
#[test]
#[ignore = "takes over the network"]
fn steps_aside_while_windows_ignores_the_card() {
    let doorman = Doorman::start(&format!("block {CURL} *\nblock * example.org"));
    assert!(!loads_with_dotnet("https://example.org"));
    for option in ["forwarding", "weakhostsend"] {
        let mut before = Kept::open();
        assert!(before.answers(), "with Doorman");
        let card = CardWith::new(option);
        wait_until(|| request("1.1.1.1:80").is_ok()); // Windows doesn't always tell Doorman. Then it notices with this.
        let is_told = |line: &str| line.starts_with("Windows ignores which network card Doorman uses");
        assert!(iter::from_fn(|| doorman.log.recv_timeout(Duration::from_secs(20)).ok()).any(|line| is_told(&line)));
        assert!(loads_with_dotnet("https://example.com"), "the others go on, without Doorman");
        assert!(!loads_with_curl("https://example.com"), "the rules for apps still count");
        let mut meanwhile = Kept::open();
        assert!(before.answers() && meanwhile.answers(), "open connections go on");
        drop(card);
        wait_until(|| !loads_with_dotnet("https://example.org"));
        assert!(loads_with_dotnet("https://example.com"));
        assert!(before.answers() && meanwhile.answers(), "also when Doorman comes back");
    }
}

/// A connection that an app uses again and again.
struct Kept(TcpStream);

impl Kept {
    fn open() -> Self {
        let connection = TcpStream::connect("1.1.1.1:80").unwrap();
        connection.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self(connection)
    }

    /// Whether the server answers once more.
    fn answers(&mut self) -> bool {
        let is_sent = self.0.write_all(b"HEAD / HTTP/1.1\r\nHost: 1.1.1.1\r\n\r\n").is_ok();
        let mut answer = [0; 4_000];
        is_sent && self.0.read(&mut answer).is_ok_and(|length| answer[..length].starts_with(b"HTTP/1.1 "))
    }
}

/// The network card that leads to the internet has this option until the value is dropped.
struct CardWith {
    option: &'static str,
    /// Its number.
    card: String,
}

impl CardWith {
    fn new(option: &'static str) -> Self {
        let everywhere = "0.0.0.0/0".parse().unwrap();
        let ways = interfaces::routes().unwrap().into_iter().filter(|route| route.prefix == everywhere);
        let best = ways.filter(|route| route.router.is_some()).min_by_key(|route| route.metric).unwrap();
        let it = Self { option, card: best.interface.to_string() };
        it.set("enabled");
        it
    }

    /// PowerShell can do this too, but it needs 24 seconds for it on GitHub's machines with ARM.
    fn set(&self, state: &str) {
        let option = format!("{}={state}", self.option);
        run("netsh.exe", &["interface", "ipv4", "set", "interface", &self.card, &option, "store=active"]);
    }
}

impl Drop for CardWith {
    fn drop(&mut self) {
        self.set("disabled");
    }
}

/// Apps connect all the time, also at the moment when Doorman starts, or goes off and on.
#[test]
#[ignore = "takes over the network"]
fn no_connection_fails_while_it_comes_and_goes() {
    let (is_over, over) = channel::<()>();
    let app = thread::spawn(move || {
        let (start, mut count, mut failed) = (Instant::now(), 0, Vec::new());
        while over.recv_timeout(Duration::from_millis(5)) == Err(RecvTimeoutError::Timeout) {
            count += 1;
            if let Err(error) = request("1.1.1.1:80") {
                failed.push((start.elapsed(), error.to_string()));
            }
        }
        (count, failed)
    });
    thread::sleep(Duration::from_millis(500));
    let firewall = Doorman::start("");
    for command in ["off", "on", "off", "on"] {
        thread::sleep(Duration::from_millis(1500));
        assert!(doorman(&[command]).status().unwrap().success());
        firewall.expect(command);
    }
    thread::sleep(Duration::from_millis(1500));
    drop(is_over);
    let (count, failed) = app.join().unwrap();
    assert!(count > 100, "{count} connections say little"); // how many there are depends on the network
    assert!(failed.is_empty(), "{} of {count}: {failed:?}", failed.len());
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
    let call = Call::to(TIME_SERVER);
    assert!(call.goes_on());
    change("block");
    wait_until(|| !call.goes_on());
    doorman.expect(&format!("block {program} {TIME_SERVER}"));
    assert!(messages.go_on());
    let over_tcp = TIME_SERVER.replace(":123", ":80");
    assert!(request(&over_tcp).is_err());
    doorman.expect(&format!("block {program} {over_tcp}"));
    change("remove");
    wait_until(|| call.goes_on());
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
    thread::sleep(Duration::from_millis(500)); // until Windows has the filters
    let start = Instant::now();
    assert!(!messages.go_on());
    assert!(start.elapsed() < Duration::from_secs(1), "the app hears it, and doesn't wait for an answer");
    change("remove");
    assert!(Messages::to("1.1.1.1:80").go_on());
}

/// A program that runs beside the test.
struct Helper(Child);

impl Helper {
    fn start(program: &str, arguments: &[&str]) -> Self {
        Self(Command::new(program).args(arguments).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
    }

    /// Waits until it accepts connections at this port.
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

/// One speaks HTTP over TLS, and the others VLESS over TLS, also in a WebSocket.
#[test]
#[ignore = "takes over the network"]
fn chosen_apps_connect_through_a_proxy() {
    const ID: &str = "d342d11e-d424-4583-b36e-524ab1f0afa4";
    let _doorman = Doorman::start("");
    let folder = env::temp_dir().join("doorman-proxies");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| folder.join(name).to_str().unwrap().to_string();
    let change = |arguments: &[&str]| {
        let output = doorman(arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    let asked = || fs::read_to_string(file("asked")).unwrap_or_default().replace('\r', "");

    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/proxies.py");
    let _with_tls = Helper::start("python.exe", &[script, folder.to_str().unwrap()]).at(18443);
    run("certutil.exe", &["-addstore", "-f", "Root", &file("ca.pem")]);
    change(&["proxy", "add", "tls", "https://me:secret@localhost:18443"]);
    assert!(change(&["proxy", "test", "tls"]).starts_with("The proxy tls works."));
    change(&["proxy", "use", "tls", CURL]);
    assert_loads("https://example.com");
    assert_eq!(asked(), "captive.apple.com:80\nexample.com:443\n");
    assert!(loads_with_dotnet("https://example.com"));
    assert_eq!(asked().lines().count(), 2, "another app connects directly");
    change(&["proxy", "use", "tls", "*"]);
    assert!(loads_with_dotnet("https://example.com"), "the proxy's own connections go directly");
    assert!(asked().lines().filter(|line| *line == "example.com:443").count() >= 2);
    let log = change(&["log"]);
    assert!(log.lines().any(|line| line.contains("curl.exe") && line.ends_with(",tls")), "{log}");
    change(&["proxy", "forget", "*"]);

    // Its certificate is for another name.
    change(&["proxy", "add", "tls", "https://me:secret@127.0.0.1:18443"]);
    assert!(!loads_with_curl("https://example.com"), "it never connects directly instead");
    let problem = doorman(&["proxy", "test", "tls"]).output().unwrap().stderr;
    assert_eq!(String::from_utf8(problem).unwrap().trim(), "doorman: its certificate isn’t valid");

    let xray = env::var("XRAY").expect("the path of an Xray for the test");
    let path = |name: &str| file(name).replace('\\', "/");
    let inbound = |port: u16, network: &str| {
        format!(
            r#"{{"listen":"127.0.0.1","port":{port},"protocol":"vless","settings":{{"clients":[{{"id":"{ID}"}}],"decryption":"none"}},"streamSettings":{{"network":"{network}","security":"tls","tlsSettings":{{"certificates":[{{"certificateFile":"{}","keyFile":"{}"}}]}},"wsSettings":{{"path":"/chat"}}}}}}"#,
            path("server.pem"),
            path("server.key")
        )
    };
    let (tcp, web_socket) = (inbound(18444, "tcp"), inbound(18445, "ws"));
    fs::write(
        file("xray.json"),
        format!(r#"{{"inbounds":[{tcp},{web_socket}],"outbounds":[{{"protocol":"freedom"}}]}}"#),
    )
    .unwrap();
    let _server = Helper::start(&xray, &["run", "-c", &file("xray.json")]).at(18445);
    for address in [
        format!("vless://{ID}@localhost:18444?security=tls&type=tcp"),
        format!("vless://{ID}@localhost:18445?security=tls&type=ws&path=%2Fchat"),
    ] {
        change(&["proxy", "add", "tls", &address]);
        assert!(change(&["proxy", "test", "tls"]).starts_with("The proxy tls works."));
        change(&["proxy", "use", "tls", "*"]);
        assert_loads("https://example.com");
        let large = curl(&["--output", "NUL", "--write-out", "%{size_download}", LARGE_FILE]);
        assert!(large.trim().parse::<u64>().unwrap() > 900_000, "{large}");
    }
    run("certutil.exe", &["-delstore", "Root", "Doorman Test CA"]);
    fs::remove_file(rules_file().with_extension("proxies")).unwrap();
}

/// Doorman's own downloads: a list with thousands of hosts, and the icon of a site that an app has used.
#[test]
#[ignore = "takes over the network"]
fn gets_blocklists_and_icons() {
    const LIST: &str = "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts";
    let _doorman = Doorman::start("");
    assert_loads("https://www.python.org");
    assert!(doorman(&["add-blocklist", LIST]).status().unwrap().success());
    let list = || {
        let lists = BlocklistStatus::read(ACTIVITY_SOCKET).unwrap();
        lists.into_iter().find(|list| list.source.to_string() == LIST).unwrap()
    };
    wait_until(|| BlocklistStatus::read(ACTIVITY_SOCKET).is_ok_and(|lists| !lists.is_empty()) && !list().waits);
    assert!(list().entries > 50_000, "{:?}", list());
    assert!(!loads_with_curl("https://ad.doubleclick.net"));
    assert_loads("https://example.com");
    BlocklistStatus::update(ACTIVITY_SOCKET).unwrap();
    wait_until(|| !list().waits);
    assert_eq!(list().problem, None, "the server still has the same version");
    let icon = Site::of(&"www.python.org".parse().unwrap()).icon(ACTIVITY_SOCKET).unwrap();
    assert!(icon.len() > 100, "{}", icon.len());
    assert!(doorman(&["delete-blocklist", LIST]).status().unwrap().success());
}

#[test]
#[ignore = "takes over the network"]
fn leaves_connections_within_this_pc_alone() {
    let _doorman = Doorman::start(&format!("block {CURL} *"));
    let port = serve_page("0.0.0.0:0");
    assert_loads(&format!("http://127.0.0.1:{port}"));
    let own_address = own_address();
    assert_loads(&format!("http://{own_address}:{port}"));
}

#[test]
#[ignore = "takes over the network"]
fn covers_ipv6() {
    let _network = DeadNetwork::new();
    let doorman = Doorman::start(&format!("block {CURL} 2001:db8:1::1"));
    let result = curl(&["http://[2001:db8:1::1]/"]);
    let refuses_quic = refuses_quic("[2001:db8:1::1]:443");
    doorman.expect(&format!("block {CURL} [2001:db8:1::1]:80"));
    assert!(result.contains("reset"), "{result}");
    assert!(refuses_quic);
}

/// An app hears that it is connected before Doorman is. So it stays at an address that doesn't answer.
#[test]
#[ignore = "takes over the network"]
fn finds_the_address_of_a_host_that_answers() {
    let _network = DeadNetwork::new();
    let doorman = Doorman::start("");
    let alive = "example.com:80".to_socket_addrs().unwrap().find(SocketAddr::is_ipv4).unwrap();
    let _host = TwoAddresses::new("two.example.com", ["2001:db8:1::1", &alive.ip().to_string()]);
    let result = curl(&["--resolve", "two.example.com:80:2001:db8:1::1", "http://two.example.com/"]);
    assert!(!result.contains("curl: ("), "without IPv6: {result}");
    doorman.expect(&format!("two.example.com:80 answers at {}, not at 2001:db8:1::1", alive.ip()));
}

#[test]
#[ignore = "takes over the network"]
fn a_large_download_arrives_intact_and_is_counted() {
    let _doorman = Doorman::start("");
    let url = "https://static.rust-lang.org/dist/rust-std-1.90.0-x86_64-apple-darwin.tar.xz";
    let file = env::temp_dir().join("doorman-test.download");
    let used_before = data_used_by_curl();
    curl(&["--max-time", "60", "--output", file.to_str().unwrap(), url]);
    let (size, used) = (fs::metadata(&file).unwrap().len(), data_used_by_curl() - used_before);
    assert!((size..size + size / 50).contains(&used), "counted {used} bytes for a file with {size}"); // encryption adds some
    let expected = curl(&[&format!("{url}.sha256")]);
    let actual: String = Sha256::digest(fs::read(&file).unwrap()).iter().map(|byte| format!("{byte:02x}")).collect();
    fs::remove_file(file).unwrap();
    assert_eq!(Some(actual.as_str()), expected.split(' ').next());
}

#[test]
#[ignore = "takes over the network"]
fn a_speed_limit_slows_a_download() {
    let _doorman = Doorman::start("slow * static.rust-lang.org to 4 Mbit/s");
    let start = Instant::now();
    let size = curl(&["--max-time", "60", "--output", "NUL", "--write-out", "%{size_download}", LARGE_FILE]);
    let (bits, seconds) = (size.trim().parse::<f64>().unwrap() * 8.0, start.elapsed().as_secs_f64());
    let expected = bits / 4e6;
    assert!((expected * 0.7..expected * 1.5 + 1.0).contains(&seconds), "{bits} bits took {seconds} s, not {expected}");
}

#[test]
#[ignore = "takes over the network"]
fn puts_the_network_back_when_it_stops() {
    let before = network_settings();
    let doorman = Doorman::start(&format!("block {CURL} *"));
    assert_ne!(network_settings(), before);
    assert!(!loads_with_curl("https://example.com"));
    drop(doorman);
    assert_eq!(network_settings(), before);
    assert_loads("https://example.com");
}

/// Then apps connect directly, as if it weren't there. What is open stays open.
#[test]
#[ignore = "takes over the network"]
fn someone_can_switch_it_off_and_on() {
    let firewall = Doorman::start(&format!("block {CURL} example.com\nslow * static.rust-lang.org to 0.4 Mbit/s"));
    let mut download = Command::new(CURL);
    let mut download = download.args(["--silent", "--max-time", "25", "--output", "NUL", LARGE_FILE]).spawn().unwrap();
    assert!(!loads_with_curl("https://example.com"));
    let own_address = |site: &str| {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        socket.connect(site).unwrap();
        socket.local_addr().unwrap().ip()
    };
    let with_doorman = own_address("1.1.1.1:53");
    assert!(doorman(&["off"]).status().unwrap().success());
    firewall.expect("off");
    wait_until(|| own_address("1.1.1.1:53") != with_doorman);
    assert_loads("https://example.com");
    assert!(doorman(&["on"]).status().unwrap().success());
    firewall.expect("on");
    wait_until(|| own_address("1.1.1.1:53") == with_doorman);
    assert!(!loads_with_curl("https://example.com"));
    let end = download.wait().unwrap().code();
    assert!([Some(0), Some(28)].contains(&end), "the download is complete, or its time was over: {end:?}");
}

#[test]
#[ignore = "takes over the network"]
fn runs_only_once() {
    let _doorman = Doorman::start("");
    let second = doorman(&["run"]).output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
}

/// Windows runs it like that, before anyone logs in.
#[test]
#[ignore = "takes over the network"]
fn runs_as_a_service() {
    const THE_SERVICE: &str = "SERVICES eq Doorman";
    fs::write(rules_file(), format!("allow * *\nblock {CURL} example.com\n")).unwrap();
    let program = env!("CARGO_BIN_EXE_doorman");
    let command = format!("\"{program}\" --rules \"{}\" run", rules_file().display());
    run("sc.exe", &["create", "Doorman", "binPath=", &command]);
    let _end = end_later(THE_SERVICE.to_string());
    let started = doorman(&["start"]).output().unwrap();
    let is_running = run("sc.exe", &["query", "Doorman"]).contains("RUNNING");
    let is_blocked = !loads_with_curl("https://example.com");
    let recent = Activity::read(ACTIVITY_SOCKET).map(|activity| activity.recent.len());
    let quit = doorman(&["quit"]).output().unwrap();
    let has_stopped = run("sc.exe", &["query", "Doorman"]).contains("STOPPED");
    run("sc.exe", &["start", "Doorman"]);
    let quit_at_once = doorman(&["quit"]).output().unwrap();
    run("taskkill.exe", &["/F", "/FI", THE_SERVICE]); // without its rules, it would let nobody through
    run("sc.exe", &["delete", "Doorman"]);
    fs::remove_file(rules_file()).unwrap();
    let problem = |output: &std::process::Output| String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(started.status.success(), "{}", problem(&started));
    assert!(is_running && is_blocked, "{is_running} {is_blocked}");
    assert!(recent.is_ok_and(|recent| recent > 0));
    assert!(quit.status.success() && has_stopped, "{}", problem(&quit));
    assert!(quit_at_once.status.success(), "{}", problem(&quit_at_once));
    assert_loads("https://example.com");
}
