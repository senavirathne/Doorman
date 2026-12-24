//! pf, the packet filter in macOS, sends new outgoing connections to Doorman.

use std::collections::BTreeSet;
use std::ffi::{CStr, c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::time::Duration;

use doorman::{Flow, LOCAL_NETWORKS};
use tokio::net::UdpSocket;
use tokio::select;
use tokio::sync::watch;
use tokio::time::timeout;

use super::address_changes::AddressChanges;
use super::{check, log, networks, read_table};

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
    /// The ports of calls and games that have to stop.
    stopped: watch::Receiver<BTreeSet<u16>>,
    address_changes: AddressChanges,
    /// Only missing if pf couldn't be switched on again.
    token: Option<Token>,
    _small_packets: SmallPackets,
}

impl PacketFilter {
    /// Sends new connections to Doorman's ports. Open TCP connections continue as they are.
    pub fn redirect(ports: Ports, stopped: watch::Receiver<BTreeSet<u16>>) -> io::Result<Self> {
        let filter = Self {
            ports,
            stopped,
            address_changes: AddressChanges::new()?,
            _small_packets: SmallPackets::new()?,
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
                Ok(()) = self.stopped.changed() => self.load().and_then(|()| end_flows()),
                change = timeout(CHECK_INTERVAL, self.address_changes.next()) => match change {
                    Ok(()) => self.load(),
                    Err(_) if rules_apply().await => Ok(()),
                    Err(_) => {
                        log("another program has reset the packet filter");
                        self.restore()
                    }
                },
            };
            if let Err(error) = result {
                log(&error.to_string());
            }
        }
    }

    fn restore(&mut self) -> io::Result<()> {
        self.token = None; // first, because the next one can get the same number, and would end with this one
        self.token = Some(Token::new()?);
        self.load()
    }

    fn load(&self) -> io::Result<()> {
        require_anchor()?;
        let rules = rules(&self.ports, &self.stopped.borrow(), &networks::tunnel_addresses());
        pfctl(&["-a", ANCHOR, "-f", "-"], &rules).map(drop)
    }
}

impl Drop for PacketFilter {
    fn drop(&mut self) {
        if let Err(error) = forget_rules() {
            log(&error.to_string());
        }
    }
}

/// pf asks its rules only when a flow begins. The ones that may go on begin again with their next packet. Connections stay
/// open, because their state belongs to no interface.
fn end_flows() -> io::Result<()> {
    let interfaces: BTreeSet<String> = CHECK_ADDRESSES.into_iter().filter_map(networks::interface_to).collect();
    interfaces.iter().try_for_each(|name| pfctl(&["-i", name, "-F", "states"], "").map(drop))
}

/// What apps exchange over UDP right now. pf counts it.
pub fn flows() -> io::Result<Vec<Flow>> {
    let ways_out = CHECK_ADDRESSES.map(networks::interface_to);
    Ok(doorman::flows(&states()?, ways_out.each_ref().map(Option::as_deref)))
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

/// Keeps macOS from leaving it to the network card to split data into packets (TSO). It would hand over
/// up to 64 KB at once, and pf drops what is larger than the 16 KB that the loopback interface takes.
/// Large uploads would stall.
struct SmallPackets {
    /// The setting from before.
    offload: libc::c_int,
}

impl SmallPackets {
    fn new() -> io::Result<Self> {
        Ok(Self { offload: set_offload(0)? })
    }
}

impl Drop for SmallPackets {
    fn drop(&mut self) {
        if let Err(error) = set_offload(self.offload) {
            log(&format!("can't turn TSO back on: {error}"));
        }
    }
}

/// Changes the setting and returns the one before.
fn set_offload(mut offload: libc::c_int) -> io::Result<libc::c_int> {
    const NAME: &CStr = c"net.inet.tcp.tso";
    let mut previous = 0;
    let mut length = size_of::<libc::c_int>();
    let (old, new) = ((&raw mut previous).cast(), (&raw mut offload).cast());
    // SAFETY: both values have the stated length.
    check(unsafe { libc::sysctlbyname(NAME.as_ptr(), old, &mut length, new, length) })?;
    Ok(previous)
}

/// The `pass` rules send new connections to the loopback interface, and the `rdr` rules turn them to
/// Doorman's port there. A packet on that interface with an address that isn't this Mac's own can only be
/// one of those.
///
/// Forwarded packets, such as a virtual machine's, have no user on this Mac and pass. Link-local IPv6
/// addresses only reach devices nearby. Port 443 of UDP is QUIC's.
///
/// macOS knows no way to this Mac's own IPv4 address in a tunnel. It would send the answers to an app there into the
/// tunnel. `reply-to` keeps them on the loopback interface.
///
/// The last rule lets all other UDP pass, as it would without it. But pf counts only what it keeps state of, and names
/// the interface only if the state belongs to one. Before that come the ports that can only reach the local network. The
/// app hears it at once.
fn rules(ports: &Ports, stopped: &BTreeSet<u16>, tunnels: &[Ipv4Addr]) -> String {
    let Ports { tcp_v4, tcp_v6, quic_v4, quic_v6 } = ports;
    let nearby = LOCAL_NETWORKS.join(", ");
    let stop = |port: &u16| {
        format!(
            "\
block return out quick on ! lo0 proto udp from any port {port} to ! <nearby>
block drop in quick on ! lo0 proto udp from ! <nearby> to any port {port}
"
        )
    };
    let stop: String = stopped.iter().map(stop).collect();
    let turn = |address: &Ipv4Addr| {
        format!(
            "\
rdr on lo0 inet proto tcp from {address} to ! <own> -> 127.0.0.1 port {tcp_v4}
rdr on lo0 inet proto udp from {address} to ! <own> port 443 -> 127.0.0.1 port {quic_v4}
"
        )
    };
    let turn: String = tunnels.iter().map(turn).collect();
    let answer = |address: &Ipv4Addr| {
        format!(
            "\
pass in quick on lo0 reply-to (lo0 127.0.0.1) inet proto {{ tcp, udp }} from {address} to 127.0.0.1 keep state
"
        )
    };
    let answer: String = tunnels.iter().map(answer).collect();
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
