//! pf, the packet filter in macOS, sends new outgoing connections to Doorman.

use std::ffi::CStr;
use std::io::{self, Write};
use std::process::{Command, Stdio};

use super::address_changes::AddressChanges;
use super::{check, log};

/// Where Doorman's rules go. `/etc/pf.conf` evaluates everything below `com.apple`, so that file stays
/// as it is. The kernel sees that `doorman` isn't one of Apple's own names there, and then keeps apps
/// from using their own network stack, which pf wouldn't see.
const ANCHOR: &str = "com.apple/doorman";

/// Marks Doorman's own connections, so they aren't redirected again. No account has this group.
const EXEMPT_GROUP: libc::gid_t = 28462;

/// Has the sockets that this process opens from now on belong to the exempt group.
pub fn join_exempt_group() -> io::Result<()> {
    // SAFETY: the call has no memory effects.
    check(unsafe { libc::setegid(EXEMPT_GROUP) })
}

/// The redirect lasts as long as this value.
pub struct PacketFilter {
    rules: String,
    address_changes: AddressChanges,
    /// pf stays on while anyone holds a token.
    token: String,
    _small_packets: SmallPackets,
}

impl PacketFilter {
    /// Sends new connections to Doorman's ports for IPv4 and IPv6. Open connections continue as they are.
    pub fn redirect(v4: u16, v6: u16) -> io::Result<Self> {
        require_anchor()?;
        let filter = Self {
            rules: rules(v4, v6),
            address_changes: AddressChanges::new()?,
            _small_packets: SmallPackets::new()?,
            token: enable()?,
        };
        filter.load()?;
        Ok(filter)
    }

    /// Never ends. The rules list this Mac's addresses, so a change means loading them again.
    pub async fn follow_address_changes(&self) {
        loop {
            self.address_changes.next().await;
            if let Err(error) = self.load() {
                log(&error.to_string());
            }
        }
    }

    fn load(&self) -> io::Result<()> {
        pfctl(&["-a", ANCHOR, "-f", "-"], &self.rules).map(drop)
    }
}

impl Drop for PacketFilter {
    fn drop(&mut self) {
        for arguments in [&["-a", ANCHOR, "-F", "all"][..], &["-X", &self.token]] {
            if let Err(error) = pfctl(arguments, "") {
                log(&error.to_string());
            }
        }
    }
}

/// Turns pf on and returns the token that lets go of it.
fn enable() -> io::Result<String> {
    let output = pfctl(&["-E"], "")?;
    let token = output.lines().find_map(|line| line.strip_prefix("Token : "));
    token.map(|token| token.trim().to_string()).ok_or_else(|| io::Error::other(format!("pf gave no token: {output}")))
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
/// addresses only reach devices nearby. QUIC runs over UDP, so it is refused: apps then use TCP instead.
fn rules(v4: u16, v6: u16) -> String {
    format!(
        "\
table <own> {{ self, 127.0.0.0/8, fe80::/10 }}
rdr pass on lo0 inet proto tcp from any to ! <own> -> 127.0.0.1 port {v4}
rdr pass on lo0 inet6 proto tcp from any to ! <own> -> ::1 port {v6}
pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto tcp all \
user != unknown group != {EXEMPT_GROUP} flags S/SA keep state
pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto tcp from any to ! fe80::/10 \
user != unknown group != {EXEMPT_GROUP} flags S/SA keep state
block return out quick on ! lo0 proto udp from any to any port 443 user != unknown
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
