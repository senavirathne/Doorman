//! pf, the packet filter in macOS, sends new outgoing connections to Doorman.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{CStr, c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::time::Duration;

use doorman::{AppPath, Flow, LOCAL_NETWORKS, OlderConnection, Stopped};
use tokio::net::UdpSocket;
use tokio::select;
use tokio::sync::watch;
use tokio::time::timeout;

use super::address_changes::AddressChanges;
use super::networks::{self, OwnAddress};
use super::{check, log_problem, read_table};

/// Where Doorman's rules go. `/etc/pf.conf` evaluates everything below `com.apple`, so that file stays
/// as it is. The kernel sees that `doorman` isn't one of Apple's own names there, and then keeps apps
/// from using their own network stack, which pf wouldn't see.
const ANCHOR: &str = "com.apple/doorman";

/// Marks Doorman's own connections, so they aren't redirected again. No account has this group.
pub const EXEMPT_GROUP: libc::gid_t = 28462;

const CHECK_INTERVAL: Duration = Duration::from_secs(5);
/// Nobody has these addresses. They are for documentation. Packets to them take the usual way out to the internet.
const CHECK_ADDRESSES: [IpAddr; 2] =
    [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1))];

/// Has the sockets that this process opens from now on belong to the exempt group.
pub fn join_exempt_group() -> io::Result<()> {
    // SAFETY: the call has no memory effects.
    check(unsafe { libc::setegid(EXEMPT_GROUP) })
}

/// Doorman's ports on the loopback interface.
#[derive(Clone, Copy)]
pub struct Ports {
    pub tcp_v4: u16,
    pub tcp_v6: u16,
    pub quic_v4: u16,
    pub quic_v6: u16,
}

/// The redirect lasts as long as this value.
pub struct PacketFilter {
    ports: Ports,
    stopped: watch::Receiver<Stopped>,
    address_changes: AddressChanges,
    /// Only missing if pf couldn't be switched on again.
    token: Option<Token>,
    /// Keeps macOS from leaving it to the network card to split data into packets (TSO). It would hand over up to 64 KB
    /// at once, and pf drops what is larger than the 16 KB that the loopback interface takes. Large uploads would stall.
    _small_packets: KernelSetting,
    /// Only while this Mac has an IPv6 address in a tunnel. macOS drops all that comes to it from another interface, and
    /// Doorman's answers come from the loopback interface. The rules drop the rest instead.
    answers_pass: Option<KernelSetting>,
}

impl PacketFilter {
    /// Sends new connections to Doorman's ports. Open ones continue as they are, until they have to stop.
    pub fn redirect(ports: Ports, stopped: watch::Receiver<Stopped>) -> io::Result<Self> {
        let mut filter = Self {
            ports,
            stopped,
            address_changes: AddressChanges::new()?,
            _small_packets: KernelSetting::change(c"net.inet.tcp.tso", 0)?,
            answers_pass: None,
            token: Some(Token::new()?),
        };
        filter.load()?;
        Ok(filter)
    }

    /// Never ends. The rules list this Mac's addresses, so a change means loading them again. They can also
    /// go missing, because other programs use pf too.
    pub async fn maintain(&mut self) {
        loop {
            let result = select! {
                Ok(()) = self.stopped.changed() => self.load().and_then(|()| end_flows(&self.stopped.borrow().flows)),
                change = timeout(CHECK_INTERVAL, self.address_changes.next()) => match change {
                    Ok(()) => self.load(),
                    Err(_) if rules_apply().await => Ok(()),
                    Err(_) => {
                        log_problem("another program has reset the packet filter", "");
                        self.restore()
                    }
                },
            };
            if let Err(error) = result {
                log_problem(&error.to_string(), "");
            }
        }
    }

    fn restore(&mut self) -> io::Result<()> {
        self.token = None; // first, because the next one can get the same number, and would end with this one
        self.token = Some(Token::new()?);
        self.load()
    }

    fn load(&mut self) -> io::Result<()> {
        require_anchor()?;
        let in_tunnels = networks::in_tunnels();
        let has_ipv6 = in_tunnels.iter().any(|own| own.address.is_ipv6());
        if !has_ipv6 {
            self.answers_pass = None; // before the rules, which are what makes up for it
        }
        let rules = rules(&self.ports, &self.stopped.borrow(), &in_tunnels);
        pfctl(&["-a", ANCHOR, "-f", "-"], &rules)?;
        if has_ipv6 && self.answers_pass.is_none() {
            match KernelSetting::change(c"net.inet6.ip6.check_interface", 0) {
                // macOS starts with 1. 0 would be from a Doorman that has crashed.
                Ok(setting) => self.answers_pass = Some(setting.or_later(1)),
                Err(error) => log_problem(&format!("IPv6 doesn't work in a VPN: {error}"), ""),
            }
        }
        Ok(())
    }
}

impl Drop for PacketFilter {
    fn drop(&mut self) {
        self.answers_pass = None; // before the rules, which are what makes up for it
        if let Err(error) = forget_rules() {
            log_problem(&error.to_string(), "");
        }
    }
}

/// pf asks its rules only when a flow begins. The ones that may go on begin again with their next packet. Connections stay
/// open, because their state belongs to no interface.
fn end_flows(stopped: &HashMap<AppPath, Vec<Flow>>) -> io::Result<()> {
    let has_to_stop = |flow: &Flow| stopped.values().flatten().any(|other| other.shares_way_with(flow));
    let interfaces: BTreeSet<String> = flows()?.into_iter().filter(has_to_stop).map(|flow| flow.interface).collect();
    interfaces.iter().try_for_each(|name| pfctl(&["-i", name, "-F", "states"], "").map(drop))
}

/// What apps exchange over UDP right now. pf counts it.
pub fn flows() -> io::Result<Vec<Flow>> {
    let ways_out = CHECK_ADDRESSES.map(networks::interface_to);
    Ok(doorman::flows(&states()?, ways_out.each_ref().map(Option::as_deref)))
}

/// The connections that pf has sent to Doorman.
pub fn connections() -> io::Result<HashSet<(SocketAddr, SocketAddr)>> {
    Ok(doorman::connections(&states()?))
}

/// Everything that pf keeps state of.
fn states() -> io::Result<Vec<u8>> {
    /// `struct pfioc_states` in xnu. Without a buffer, the kernel only sets the length.
    #[repr(C)]
    struct States {
        length: c_int,
        buffer: *mut c_void,
    }
    const DIOCGETSTATES: c_ulong = 0xc010_4419; // _IOWR('D', 25, struct pfioc_states)
    let device = File::open("/dev/pf")?;
    read_table(|buffer, length| {
        let mut states = States { length: c_int::try_from(*length).unwrap_or(c_int::MAX), buffer };
        // SAFETY: the buffer has the length that `length` holds.
        let result = unsafe { libc::ioctl(device.as_raw_fd(), DIOCGETSTATES, &raw mut states) };
        *length = usize::try_from(states.length).unwrap_or_default();
        result
    })
}

/// Without them, apps connect directly.
pub fn forget_rules() -> io::Result<()> {
    pfctl(&["-a", ANCHOR, "-F", "all"], "").map(drop)
}

/// Doorman answers QUIC at once, so silence means that a packet left this Mac.
async fn rules_apply() -> bool {
    for address in CHECK_ADDRESSES {
        let Ok(socket) = start_quic((address, 443).into()).await else { continue };
        let answer = timeout(Duration::from_secs(1), socket.recv(&mut [0; 100])).await;
        if !matches!(answer, Ok(Ok(_))) {
            return false;
        }
    }
    true
}

/// Fails if this Mac has no route to the address.
async fn start_quic(address: SocketAddr) -> io::Result<UdpSocket> {
    const VERSION_1_WITHOUT_IDS: [u8; 7] = [0xc0, 0, 0, 0, 1, 0, 0];
    let any_address: IpAddr =
        if address.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any_address, 0)).await?;
    socket.connect(address).await?;
    socket.send(&VERSION_1_WITHOUT_IDS).await?;
    Ok(socket)
}

/// pf stays on while anyone holds a token.
struct Token(String);

impl Token {
    fn new() -> io::Result<Self> {
        let output = pfctl(&["-E"], "")?;
        let token = output.lines().find_map(|line| line.strip_prefix("Token : "));
        token
            .map(|token| Self(token.trim().into()))
            .ok_or_else(|| io::Error::other(format!("pf gave no token: {output}")))
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        let _ = pfctl(&["-X", &self.0], ""); // fails if another program has switched pf off, which ends every token
    }
}

/// A setting of the kernel, which goes back to the value from before.
struct KernelSetting {
    name: &'static CStr,
    before: c_int,
}

impl KernelSetting {
    fn change(name: &'static CStr, value: c_int) -> io::Result<Self> {
        Ok(Self { name, before: set(name, value)? })
    }

    /// Goes back to this value at least.
    fn or_later(mut self, least: c_int) -> Self {
        self.before = self.before.max(least);
        self
    }
}

impl Drop for KernelSetting {
    fn drop(&mut self) {
        if let Err(error) = set(self.name, self.before) {
            log_problem(&format!("can't set {} back to {}: {error}", self.name.to_string_lossy(), self.before), "");
        }
    }
}

/// Changes a setting of the kernel, and returns the value from before.
fn set(name: &CStr, mut value: c_int) -> io::Result<c_int> {
    let mut before = 0;
    let mut length = size_of::<c_int>();
    let (old, new) = ((&raw mut before).cast(), (&raw mut value).cast());
    // SAFETY: both values have the stated length.
    check(unsafe { libc::sysctlbyname(name.as_ptr(), old, &mut length, new, length) })?;
    Ok(before)
}

/// The `pass` rules send new connections to the loopback interface, and the `rdr` rules turn them to
/// Doorman's port there. A packet on that interface with an address that isn't this Mac's own can only be
/// one of those.
///
/// Forwarded packets, such as a virtual machine's, have no user on this Mac and pass. Link-local IPv6
/// addresses only reach devices nearby. Port 443 of UDP is QUIC's.
///
/// macOS would send the answers to an address in a tunnel into the tunnel. `reply-to` keeps them on the loopback
/// interface. What comes to an IPv6 address there from anywhere else is dropped, see `answers_pass`.
///
/// The last rule lets all other UDP pass, as it would without it. But pf counts only what it keeps state of, and names
/// the interface only if the state belongs to one. Before that come the ports that blocked apps use, either to the
/// internet or to the local network. The app hears it at once.
///
/// An older connection that has to stop comes to Doorman's port too, but nobody knows it there. So macOS resets it, and the
/// app hears it with the next thing that it sends.
fn rules(ports: &Ports, stopped: &Stopped, in_tunnels: &[OwnAddress]) -> String {
    let Ports { tcp_v4, tcp_v6, quic_v4, quic_v6 } = ports;
    let nearby = LOCAL_NETWORKS.join(", ");
    let stop = |flow: &Flow| {
        let (port, there) = (flow.local.port(), if flow.is_local() { "<nearby>" } else { "! <nearby>" });
        format!(
            "\
block return out quick on ! lo0 proto udp from any port {port} to {there}
block drop in quick on ! lo0 proto udp from {there} to any port {port}
"
        )
    };
    let end = |OlderConnection { local, remote, .. }: &OlderConnection| {
        let (family, loopback) = if local.is_ipv4() { ("inet", "127.0.0.1") } else { ("inet6", "::1") };
        let [here, there] = [local, remote].map(|end| format!("{} port {}", end.ip(), end.port()));
        format!(
            "\
pass out quick on ! lo0 route-to (lo0 {loopback}) {family} proto tcp from {here} to {there} flags any no state
block return in quick on ! lo0 {family} proto tcp from {there} to {here}
"
        )
    };
    let flows = stopped.flows.values().flatten().map(stop);
    let stop: String = flows.chain(stopped.connections.iter().map(end)).collect();
    let in_tunnel = |OwnAddress { address, interface, .. }: &OwnAddress| {
        let (family, loopback, tcp, quic) = match address {
            IpAddr::V4(_) => ("inet", "127.0.0.1", tcp_v4, quic_v4),
            IpAddr::V6(_) => ("inet6", "::1", tcp_v6, quic_v6),
        };
        let turn = format!(
            "\
rdr on lo0 {family} proto tcp from {address} to ! <own> -> {loopback} port {tcp}
rdr on lo0 {family} proto udp from {address} to ! <own> port 443 -> {loopback} port {quic}
"
        );
        let answer = format!(
            "\
pass in quick on lo0 reply-to (lo0 {loopback}) {family} proto {{ tcp, udp }} from {address} to {loopback} keep state
"
        );
        let check = match address {
            IpAddr::V4(_) => String::new(),
            IpAddr::V6(_) => format!("block drop in quick on ! {interface} inet6 from any to {address}\n"),
        };
        (turn, answer + &check)
    };
    let (turn, answer): (String, String) = in_tunnels.iter().map(in_tunnel).unzip();
    format!(
        "\
table <own> {{ self, 127.0.0.0/8, fe80::/10 }}
table <nearby> {{ {nearby} }}
{turn}rdr pass on lo0 inet proto tcp from any to ! <own> -> 127.0.0.1 port {tcp_v4}
rdr pass on lo0 inet6 proto tcp from any to ! <own> -> ::1 port {tcp_v6}
rdr pass on lo0 inet proto udp from any to ! <own> port 443 -> 127.0.0.1 port {quic_v4}
rdr pass on lo0 inet6 proto udp from any to ! <own> port 443 -> ::1 port {quic_v6}
pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto tcp all \
user != unknown group != {EXEMPT_GROUP} flags S/SA keep state
pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto tcp from any to ! fe80::/10 \
user != unknown group != {EXEMPT_GROUP} flags S/SA keep state
pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto udp from any to any port 443 \
user != unknown keep state
pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto udp from any to ! fe80::/10 port 443 \
user != unknown keep state
{answer}{stop}pass out on ! lo0 proto udp all user != unknown keep state (if-bound)
"
    )
}

/// Without the anchor in the main rules, pf would skip Doorman's rules and let everything pass.
fn require_anchor() -> io::Result<()> {
    let main_rules = || Ok::<_, io::Error>(pfctl(&["-s", "nat"], "")? + &pfctl(&["-s", "rules"], "")?);
    let is_ready =
        |rules: &str| rules.contains("rdr-anchor \"com.apple/*\"") && rules.contains("\nanchor \"com.apple/*\"");
    if is_ready(&main_rules()?) {
        return Ok(());
    }
    pfctl(&["-f", "/etc/pf.conf"], "")?;
    if is_ready(&main_rules()?) {
        return Ok(());
    }
    Err(io::Error::other("/etc/pf.conf lacks the \"com.apple/*\" anchors that macOS puts there"))
}

/// Runs pfctl and returns what it prints. It writes some of its results to standard error.
fn pfctl(arguments: &[&str], input: &str) -> io::Result<String> {
    let mut command = Command::new("/sbin/pfctl");
    command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    child.stdin.take().expect("stdin is piped").write_all(input.as_bytes())?;
    let output = child.wait_with_output()?;
    let text = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
    if output.status.success() {
        Ok(text)
    } else {
        Err(io::Error::other(format!("pfctl {}: {}", arguments.join(" "), text.trim())))
    }
}
