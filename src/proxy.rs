//! Proxies, through which Doorman can open the connections of chosen apps and sites.

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};
use std::str::FromStr;

use crate::Hostname;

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
        let (scheme, rest) = text.trim().split_once("://").ok_or(NO_KIND)?;
        let (rest, _) = rest.split_once('#').unwrap_or((rest, "")); // a name for people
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

fn read_place(text: &str, usual_port: u16) -> Result<(String, u16), String> {
    const NO_HOST: &str = "It needs a host, such as 127.0.0.1 or proxy.example.com.";
    let (host, port) = match text.strip_prefix('[').map(|rest| rest.split_once(']').ok_or(NO_HOST)) {
        Some(parts) => {
            let (address, port) = parts?;
            (address.parse::<Ipv6Addr>().map_err(|_| NO_HOST)?.to_string(), port.strip_prefix(':'))
        }
        None => {
            let (host, port) = text.rsplit_once(':').map_or((text, None), |(host, port)| (host, Some(port)));
            let address = host.parse::<IpAddr>().map(|address| address.to_string());
            let host = address.or_else(|_| host.parse::<Hostname>().map(|name| name.to_string()));
            (host.map_err(|_| NO_HOST)?, port)
        }
    };
    let read_port =
        |text: &str| text.parse().ok().filter(|port| *port != 0).ok_or_else(|| format!("“{text}” isn’t a port."));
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
        let code = part.get(..2).and_then(|digits| u8::from_str_radix(digits, 16).ok());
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

impl FromStr for UserId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let digits = text.trim().replace('-', "");
        let number = (digits.len() == 32).then(|| u128::from_str_radix(&digits, 16).ok()).flatten();
        let number = number.ok_or_else(|| format!("“{text}” isn’t a user ID, such as d342d11e-…."))?;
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
