//! Proxies, through which Doorman can open the connections of chosen apps and sites.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use crate::rule::{Specificity, specificity};
use crate::tunnel::PATIENCE;
use crate::{App, AppPath, Connection, Country, Destination, Host, Hostname, Invalid, ProxyName, activity};

/// How to reach a proxy, such as `socks5://me:secret@127.0.0.1:1080`. Only `with_secrets` shows the secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    pub(crate) protocol: Protocol,
    /// A name or an address.
    pub(crate) host: String,
    pub(crate) port: u16,
    /// The name that the certificate has to be for. None without TLS.
    pub(crate) certificate: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Protocol {
    Socks5(Option<Login>),
    Http(Option<Login>),
    Vless { user: Option<UserId>, web_socket: Option<WebSocket> },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Login {
    pub(crate) name: String,
    /// None until someone has typed it.
    pub(crate) password: Option<String>,
}

/// Such as `d342d11e-d424-4583-b36e-524ab1f0afa4`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct UserId(pub(crate) [u8; 16]);

/// What to ask the server for.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WebSocket {
    pub(crate) host: String,
    pub(crate) path: String,
}

/// Those that someone has added. Only root can read their file, because it has the passwords.
pub struct Proxies {
    file: PathBuf,
}

/// Of a proxy that works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProxyTest {
    pub time: Duration,
    /// Many proxies in companies refuse every port but 443.
    pub is_only_for_https: bool,
}

/// Such as `work /Applications/Slack.app *`: which connections go through a proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyRule {
    /// None if they connect directly, as an exception from a wider rule.
    pub proxy: Option<ProxyName>,
    pub app: App,
    pub place: ProxyPlace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyPlace {
    To(Destination),
    /// Every server there, as far as public records say.
    In(Country),
}

impl Proxies {
    /// The file is next to the rules, such as `/etc/doorman.proxies`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("proxies") }
    }

    /// Asks a running firewall for the list as people may see it, without the passwords.
    pub fn read(socket: impl AsRef<Path>) -> io::Result<String> {
        activity::ask(socket.as_ref(), "proxies")
    }

    /// Asks a running firewall to load a page through a proxy. An error says what is wrong.
    pub fn test(socket: impl AsRef<Path>, name: &ProxyName) -> io::Result<ProxyTest> {
        let answer = activity::ask_within(PATIENCE * 2, socket.as_ref(), &format!("proxy {name}"))?;
        let answer = String::from_utf8_lossy(&answer);
        let read = |time: &str| time.trim().parse().map(Duration::from_millis).map_err(io::Error::other);
        match answer.split_once(' ') {
            Some(("works", time)) => Ok(ProxyTest { time: read(time)?, is_only_for_https: false }),
            Some(("works-for-https", time)) => Ok(ProxyTest { time: read(time)?, is_only_for_https: true }),
            Some((_, problem)) => Err(io::Error::other(problem.trim().to_string())),
            None => Err(ErrorKind::UnexpectedEof.into()),
        }
    }

    pub fn list(&self) -> io::Result<Vec<(ProxyName, Proxy)>> {
        let text = match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            text => text?,
        };
        let lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'));
        let read = |(index, line): (usize, &str)| {
            let (name, proxy) = line.trim().split_once(' ')?;
            Some((name.parse().ok()?, proxy.parse().ok()?)).ok_or(index).ok()
        };
        let proxies: BTreeMap<ProxyName, Proxy> = lines
            .map(|(index, line)| {
                let mistake = || format!("{}: line {} isn’t a proxy", self.file.display(), index + 1);
                read((index, line)).ok_or_else(|| io::Error::new(ErrorKind::InvalidData, mistake()))
            })
            .collect::<io::Result<_>>()?;
        Ok(proxies.into_iter().collect())
    }

    pub fn find(&self, name: &ProxyName) -> io::Result<Option<Proxy>> {
        Ok(self.list()?.into_iter().find(|(other, _)| other == name).map(|(_, proxy)| proxy))
    }

    /// Takes the place of another one with this name.
    pub fn add(&self, name: &ProxyName, proxy: Proxy) -> io::Result<()> {
        let mut proxies: BTreeMap<_, _> = self.list()?.into_iter().collect();
        proxies.insert(name.clone(), proxy);
        self.save(&proxies)
    }

    /// Says whether it was there.
    pub fn remove(&self, name: &ProxyName) -> io::Result<bool> {
        let mut proxies: BTreeMap<_, _> = self.list()?.into_iter().collect();
        let was_there = proxies.remove(name).is_some();
        self.save(&proxies)?;
        Ok(was_there)
    }

    fn save(&self, proxies: &BTreeMap<ProxyName, Proxy>) -> io::Result<()> {
        let line = |(name, proxy): (&ProxyName, &Proxy)| format!("{name} {}\n", proxy.with_secrets());
        let new = self.file.with_extension("proxies-new");
        let _ = fs::remove_file(&new); // the one of a crash could be open to others
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        file.write_all(proxies.iter().map(line).collect::<String>().as_bytes())?;
        fs::rename(new, &self.file)
    }
}

/// These parts of macOS find out where a proxy is, and let people sign in to a network such as a hotel's. If they waited
/// for the proxy, nobody could reach it. So they need a rule of their own to go through one.
const FIRST_STEPS: [&str; 3] = [
    "/usr/sbin/mDNSResponder",
    "/usr/libexec/captiveagent",
    "/System/Library/CoreServices/Captive Network Assistant.app",
];

impl ProxyRule {
    /// The country is that of the server.
    pub(crate) fn covers(&self, connection: &Connection, country: Option<Country>) -> bool {
        let is_there = match &self.place {
            ProxyPlace::To(destination) => destination.includes(connection),
            ProxyPlace::In(place) => country == Some(*place),
        };
        is_there && self.is_for(&connection.app)
    }

    /// Whether it is for a site, and this can be a connection to it. The app hasn't named its host yet.
    pub(crate) fn could_cover(&self, connection: &Connection) -> bool {
        let ProxyPlace::To(Destination { host, port }) = &self.place else { return false };
        let has_name = matches!(host, Host::Site(_) | Host::Domain(_) | Host::Pattern(_) | Host::Name(_));
        has_name && port.is_none_or(|port| port == connection.address.port()) && self.is_for(&connection.app)
    }

    fn is_for(&self, app: &AppPath) -> bool {
        match &self.app {
            App::Any => !FIRST_STEPS.contains(&app.bundle().as_str()),
            chosen => chosen.includes(app),
        }
    }

    /// How narrow it is. A country is narrower than everywhere, and wider than any site.
    pub(crate) fn specificity(&self) -> (u8, Specificity) {
        let (kind, destination) = match &self.place {
            ProxyPlace::To(destination) if destination.host == Host::Any => (0, destination),
            ProxyPlace::In(_) => (1, &Destination::EVERYTHING),
            ProxyPlace::To(destination) => (2, destination),
        };
        (kind, specificity(&self.app, destination))
    }
}

impl ProxyPlace {
    pub const EVERYWHERE: Self = Self::To(Destination::EVERYTHING);
}

const COUNTRY: &str = "country:";

impl FromStr for ProxyPlace {
    type Err = Invalid;

    /// Such as `site:example.com`, `203.0.113.7:22`, `country:DE` or `country:Germany`.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text.strip_prefix(COUNTRY) {
            Some(country) => Country::named(country).map(Self::In).ok_or(Invalid),
            None => text.parse().map(Self::To),
        }
    }
}

impl fmt::Display for ProxyPlace {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::To(destination) => write!(formatter, "{destination}"),
            Self::In(country) => write!(formatter, "{COUNTRY}{country}"),
        }
    }
}

impl FromStr for ProxyRule {
    type Err = Invalid;

    /// An app's path may hold spaces.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (proxy, rest) = text.trim().split_once(' ').ok_or(Invalid)?;
        let (app, place) = rest.rsplit_once(' ').ok_or(Invalid)?;
        let proxy = (proxy != ProxyName::NONE).then(|| proxy.parse()).transpose()?;
        Ok(Self { proxy, app: app.trim().parse()?, place: place.parse()? })
    }
}

impl fmt::Display for ProxyRule {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let proxy = self.proxy.as_ref().map_or(ProxyName::NONE.to_string(), ProxyName::to_string);
        write!(formatter, "{proxy} {} {}", self.app, self.place)
    }
}

impl Proxy {
    /// What someone still has to type, where nobody else can see it.
    pub fn missing_secret(&self) -> Option<&'static str> {
        match &self.protocol {
            Protocol::Socks5(Some(Login { password: None, .. }))
            | Protocol::Http(Some(Login { password: None, .. })) => Some("password"),
            Protocol::Vless { user: None, .. } => Some("user ID"),
            _ => None,
        }
    }

    pub fn add_secret(&mut self, secret: &str) -> Result<(), String> {
        match &mut self.protocol {
            Protocol::Socks5(Some(login)) | Protocol::Http(Some(login)) => login.password = Some(secret.to_string()),
            Protocol::Vless { user, .. } => *user = Some(secret.parse()?),
            _ => {}
        }
        Ok(())
    }

    /// The whole address, for a file that only root can read.
    pub fn with_secrets(&self) -> String {
        let user = match &self.protocol {
            Protocol::Socks5(Some(Login { name, password })) | Protocol::Http(Some(Login { name, password })) => {
                let password = password.iter().map(|password| format!(":{}", encode(password))).collect::<String>();
                format!("{}{password}@", encode(name))
            }
            Protocol::Vless { user: Some(user), .. } => format!("{user}@"),
            _ => String::new(),
        };
        let mut address = format!("{}://{user}{}", self.scheme(), self.place());
        if let (Protocol::Vless { web_socket, .. }, Some(name)) = (&self.protocol, &self.certificate) {
            address += &format!("?sni={}", encode(name));
            if let Some(WebSocket { host, path }) = web_socket {
                address += &format!("&type=ws&host={}&path={}", encode(host), encode(path));
            }
        }
        address
    }

    /// Whether a connection to one of its addresses leads to the proxy itself. With TLS, others can have the same address,
    /// such as all the sites behind Cloudflare.
    pub(crate) fn is_wanted_by(&self, connection: &Connection) -> bool {
        self.certificate.as_ref().is_none_or(|name| name.parse().ok() == connection.host)
    }

    /// Where it is, if it doesn't have a name.
    pub(crate) fn address(&self) -> Option<SocketAddr> {
        let is_here = self.host == "localhost";
        let address = if is_here { Some(Ipv4Addr::LOCALHOST.into()) } else { self.host.parse().ok() };
        address.map(|address| SocketAddr::new(address, self.port))
    }

    fn scheme(&self) -> &'static str {
        match (&self.protocol, &self.certificate) {
            (Protocol::Socks5(_), _) => "socks5",
            (Protocol::Http(_), None) => "http",
            (Protocol::Http(_), Some(_)) => "https",
            (Protocol::Vless { .. }, _) => "vless",
        }
    }

    pub(crate) fn place(&self) -> String {
        let Self { host, port, .. } = self;
        if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
    }
}

/// Without the secrets.
impl fmt::Display for Proxy {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let (user, kind) = match &self.protocol {
            Protocol::Socks5(Some(login)) | Protocol::Http(Some(login)) => (format!("{}@", encode(&login.name)), ""),
            Protocol::Vless { web_socket: Some(_), .. } => (String::new(), "?type=ws"),
            _ => (String::new(), ""),
        };
        write!(formatter, "{}://{user}{}{kind}", self.scheme(), self.place())
    }
}

impl fmt::Debug for Proxy {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl FromStr for Proxy {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        const NO_KIND: &str = "It starts with socks5://, http://, https:// or vless://.";
        const TYPE_IT_LATER: &str = "The password has # or ? in it. Leave it out here, and Doorman asks for it.";
        let (scheme, rest) = text.trim().split_once("://").ok_or(NO_KIND)?;
        let (rest, name) = rest.split_once('#').unwrap_or((rest, "")); // only people need it
        let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (user, place) = rest.rsplit_once('@').map_or((None, rest), |(user, place)| (Some(user), place));
        let scheme = scheme.to_ascii_lowercase();
        let usual_port = match scheme.as_str() {
            "socks5" | "socks5h" => 1080,
            "http" => 80,
            "https" | "vless" => 443,
            _ => return Err(NO_KIND.to_string()),
        };
        // What stands before it would become the host, and a part of the password the port.
        if scheme != "vless" && [query, name].iter().any(|rest| rest.contains('@')) {
            return Err(TYPE_IT_LATER.to_string());
        }
        let (host, port) = read_place(place, usual_port)?;
        let (protocol, certificate) = match scheme.as_str() {
            "http" => (Protocol::Http(user.map(Login::read)), None),
            "https" => (Protocol::Http(user.map(Login::read)), Some(host.clone())),
            "vless" => {
                let options = VlessOptions::read(query)?;
                let user = user.map(|user| decode(user).parse()).transpose()?;
                let name = options.certificate.unwrap_or_else(|| host.clone());
                let web_socket =
                    options.path.map(|path| WebSocket { host: options.host.unwrap_or(name.clone()), path });
                (Protocol::Vless { user, web_socket }, Some(name))
            }
            _ => (Protocol::Socks5(user.map(Login::read)), None),
        };
        Ok(Self { protocol, host, port, certificate })
    }
}

impl Login {
    fn read(text: &str) -> Self {
        let (name, password) = text.split_once(':').map_or((text, None), |(name, password)| (name, Some(password)));
        Self { name: decode(name), password: password.map(decode) }
    }
}

/// What can follow the address of a VLESS server in the links that people share.
#[derive(Default)]
struct VlessOptions {
    certificate: Option<String>,
    host: Option<String>,
    /// Only for a WebSocket.
    path: Option<String>,
}

impl VlessOptions {
    fn read(query: &str) -> Result<Self, String> {
        let mut options = Self::default();
        let (mut is_web_socket, mut path) = (false, "/".to_string());
        for (name, value) in form_urlencoded::parse(query.as_bytes()).filter(|(_, value)| !value.is_empty()) {
            match (name.as_ref(), value.as_ref()) {
                ("security", "tls") | ("encryption", "none") => {}
                ("security", other) => {
                    return Err(format!("Doorman only knows VLESS over TLS, not with security={other}."));
                }
                ("type", kind @ ("tcp" | "ws")) => is_web_socket = kind == "ws",
                ("type", other) => return Err(format!("Doorman only knows type=tcp and type=ws, not type={other}.")),
                ("flow", other) => return Err(format!("Doorman doesn’t know flow={other}.")),
                ("allowInsecure" | "insecure", "1" | "true") => {
                    return Err("Doorman always checks the certificate, so allowInsecure can’t be used.".to_string());
                }
                ("sni", name) => options.certificate = Some(name.to_string()),
                ("host", host) => options.host = Some(host.to_string()),
                // It can end with how much data to send early, which no server needs.
                ("path", value) => path = value.split_once("?ed=").map_or(value, |(path, _)| path).to_string(),
                _ => {} // such as how to look like a certain browser
            }
        }
        options.path = is_web_socket.then_some(path);
        Ok(options)
    }
}

/// The mistakes don't repeat what someone has typed, because it can be a part of a password.
fn read_place(text: &str, usual_port: u16) -> Result<(String, u16), String> {
    const NO_HOST: &str = "It needs a host, such as 127.0.0.1 or proxy.example.com.";
    const NO_PORT: &str = "The port is a number from 1 to 65535, such as in 127.0.0.1:1080.";
    let (host, port) = match text.strip_prefix('[') {
        Some(rest) => {
            let (address, port) = rest.split_once(']').ok_or(NO_HOST)?;
            let port = if port.is_empty() { None } else { Some(port.strip_prefix(':').ok_or(NO_PORT)?) };
            (address.parse::<Ipv6Addr>().map_err(|_| NO_HOST)?.to_string(), port)
        }
        None => {
            let (host, port) = text.rsplit_once(':').map_or((text, None), |(host, port)| (host, Some(port)));
            let address = host.parse::<IpAddr>().map(|address| address.to_string());
            let host = address.or_else(|_| host.parse::<Hostname>().map(|name| name.to_string()));
            (host.map_err(|_| NO_HOST)?, port)
        }
    };
    let read_port = |text: &str| text.parse().ok().filter(|port| *port != 0).ok_or(NO_PORT);
    Ok((host, port.map_or(Ok(usual_port), read_port)?))
}

/// Such as `%2F` for a slash.
fn encode(text: &str) -> String {
    let encode = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
        byte => format!("%{byte:02X}"),
    };
    text.bytes().map(encode).collect()
}

/// A percent sign without two digits stays as it is.
fn decode(text: &str) -> String {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let digits = part.get(..2).filter(|digits| is_hexadecimal(digits));
        let code = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match code {
            Some(byte) => {
                bytes.push(byte);
                bytes.extend(&part.as_bytes()[2..]);
            }
            None => bytes.extend([b"%", part.as_bytes()].concat()),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Rust's own functions for numbers would take a plus sign too.
fn is_hexadecimal(text: &str) -> bool {
    text.bytes().all(|digit| digit.is_ascii_hexdigit())
}

impl FromStr for UserId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let digits = text.trim().replace('-', "");
        let is_id = digits.len() == 32 && is_hexadecimal(&digits);
        let number = is_id.then(|| u128::from_str_radix(&digits, 16).ok()).flatten();
        let number = number.ok_or("That isn’t a user ID, such as d342d11e-d424-4583-b36e-524ab1f0afa4.")?;
        Ok(Self(number.to_be_bytes()))
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            let dash = if [4, 6, 8, 10].contains(&index) { "-" } else { "" };
            write!(formatter, "{dash}{byte:02x}")?;
        }
        Ok(())
    }
}
