use std::str;

use crate::Hostname;

const HANDSHAKE_RECORD: u8 = 22;
const CLIENT_HELLO: u8 = 1;
const SERVER_NAME: usize = 0;
const METHODS: [&[u8]; 9] =
    [b"GET ", b"HEAD ", b"POST ", b"PUT ", b"DELETE ", b"CONNECT ", b"OPTIONS ", b"TRACE ", b"PATCH "];

/// The bytes end before they say which host the app wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Incomplete;

/// The host an app asks for in the first bytes it sends: the server name in TLS, or the Host header in
/// HTTP. None if the bytes name no host.
pub fn requested_host(bytes: &[u8]) -> Result<Option<Hostname>, Incomplete> {
    match bytes.first() {
        None => Err(Incomplete),
        Some(&HANDSHAKE_RECORD) => Ok(client_hello(bytes)?.and_then(|hello| server_name(&hello))),
        Some(_) => host_header(bytes),
    }
}

/// Whether an app talks to a proxy of its own, in plain HTTP. Then the host that it asks for isn't the server.
pub(crate) fn is_for_proxy(bytes: &[u8]) -> bool {
    let target = METHODS.iter().find_map(|method| bytes.strip_prefix(*method));
    target.is_some_and(|target| !matches!(target.first(), None | Some(b'/' | b'*')))
}

/// Whether this is certainly the beginning of a TLS handshake or of a request in HTTP. No server answers before it has the
/// rest.
pub(crate) fn needs_the_rest(bytes: &[u8]) -> bool {
    matches!(bytes, [HANDSHAKE_RECORD, 3, 0..=4, ..]) || http_request(bytes).is_some()
}

/// The path of the page that a request in plain HTTP is for. What follows a question mark is left out, because
/// it can hold passwords.
pub fn http_path(bytes: &[u8]) -> Option<String> {
    const LIMIT: usize = 200;
    let request = http_request(bytes)?;
    let path = request.split('?').next()?;
    Some(path[..path.len().min(LIMIT)].to_string())
}

/// What a request in plain HTTP is for: the web address without its host.
pub fn http_request(bytes: &[u8]) -> Option<String> {
    if !METHODS.iter().any(|method| bytes.starts_with(method)) {
        return None; // this is asked about everything that apps send
    }
    let line = str::from_utf8(bytes.split(|&byte| byte == b'\r').next()?).ok()?;
    let mut words = line.split(' ').skip(1);
    let (target, version) = (words.next()?, words.next()?);
    if !version.starts_with("HTTP/") {
        return None;
    }
    // Through a proxy, an app asks for the whole address.
    let target =
        target.strip_prefix("http://").map_or(target, |rest| rest.find('/').map_or("/", |slash| &rest[slash..]));
    let request = target.split('#').next()?;
    let is_path = request.starts_with('/') && request.bytes().all(|byte| byte.is_ascii_graphic());
    is_path.then(|| request.to_string())
}

/// Joins the TLS records that carry the ClientHello. None if they carry something else.
fn client_hello(mut bytes: &[u8]) -> Result<Option<Vec<u8>>, Incomplete> {
    let mut message = Vec::new();
    loop {
        let (&[kind, _, _, high, low], rest) = bytes.split_first_chunk().ok_or(Incomplete)?;
        if kind != HANDSHAKE_RECORD {
            return Ok(None);
        }
        let (body, rest) = rest.split_at_checked(u16::from_be_bytes([high, low]).into()).ok_or(Incomplete)?;
        message.extend(body);
        bytes = rest;
        if let Some((&kind, rest)) = message.split_first() {
            if kind != CLIENT_HELLO {
                return Ok(None);
            }
            if let Some(hello) = Fields(rest).block(3) {
                return Ok(Some(hello.to_vec()));
            }
        }
    }
}

fn server_name(hello: &[u8]) -> Option<Hostname> {
    let mut hello = Fields(hello);
    hello.take(2 + 32)?; // version and random
    hello.block(1)?; // session id
    hello.block(2)?; // cipher suites
    hello.block(1)?; // compression methods
    let mut extensions = Fields(hello.block(2)?);
    while let Some(kind) = extensions.number(2) {
        let extension = extensions.block(2)?;
        if kind == SERVER_NAME {
            let mut names = Fields(Fields(extension).block(2)?);
            names.number(1)?; // name type: a host name is the only one
            return str::from_utf8(names.block(2)?).ok()?.parse().ok();
        }
    }
    None
}

/// Takes the fields of a TLS message off its front, one after another. None if it ends too early.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (field, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(field)
    }

    fn number(&mut self, size: usize) -> Option<usize> {
        Some(self.take(size)?.iter().fold(0, |number, &byte| (number << 8) | usize::from(byte)))
    }

    /// Bytes that follow their own length, a number of `size` bytes.
    fn block(&mut self, size: usize) -> Option<&'a [u8]> {
        let length = self.number(size)?;
        self.take(length)
    }
}

fn host_header(bytes: &[u8]) -> Result<Option<Hostname>, Incomplete> {
    if !METHODS.iter().any(|method| bytes.starts_with(method)) {
        let may_become_a_request = METHODS.iter().any(|method| method.starts_with(bytes));
        return if may_become_a_request { Err(Incomplete) } else { Ok(None) };
    }
    for line in bytes.split_inclusive(|&byte| byte == b'\n').skip(1) {
        let line = line.strip_suffix(b"\n").ok_or(Incomplete)?.trim_ascii();
        if line.is_empty() {
            return Ok(None);
        }
        if let Some((name, value)) = line.split_at_checked(5)
            && name.eq_ignore_ascii_case(b"host:")
        {
            let host = value.split(|&byte| byte == b':').next().unwrap_or_default().trim_ascii();
            return Ok(str::from_utf8(host).ok().and_then(|host| host.parse().ok()));
        }
    }
    Err(Incomplete)
}
