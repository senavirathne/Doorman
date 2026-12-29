//! Gets files from the web, with the part of Windows that its own services use for that (WinHTTP). Only takes what is there
//! with HTTPS.

use std::ffi::c_void;
use std::io::{self, ErrorKind};
use std::ptr;
use std::time::{Duration, Instant};

use doorman::{Download, ListAddress};
use doorman_network::windows::wide;
use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_CONNECTION_ERROR, ERROR_WINHTTP_NAME_NOT_RESOLVED,
    ERROR_WINHTTP_REDIRECT_FAILED, ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_TIMEOUT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DECOMPRESSION_FLAG_DEFLATE, WINHTTP_DECOMPRESSION_FLAG_GZIP,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DECOMPRESSION, WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS, WINHTTP_QUERY_ETAG,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};

/// Says nothing about this PC, not even that it has Doorman.
const AGENT: &str = "Mozilla/5.0 (compatible)";
const END_OF_HEADER: &[u8] = b"</head>";

/// A small file such as an icon, or a page up to the end of its header. No more than either needs.
pub fn page(address: &str) -> io::Result<Vec<u8>> {
    const MOST: usize = 200_000;
    let mut answer = Answer::get(address, None, 3, Duration::from_secs(4))?;
    let (mut bytes, mut buffer) = (Vec::new(), [0; 16 * 1024]);
    loop {
        let length = answer.read(&mut buffer)?;
        let searched = bytes.len().saturating_sub(END_OF_HEADER.len());
        bytes.extend(&buffer[..length]);
        let is_enough = bytes[searched..].windows(END_OF_HEADER.len()).any(|part| part == END_OF_HEADER);
        if length == 0 || is_enough || bytes.len() > MOST {
            return Ok(bytes);
        }
    }
}

/// A blocklist, unless the server still has the version that Doorman knows, by the server's ETag.
pub fn download(address: &ListAddress, known: Option<&str>) -> io::Result<Download> {
    const MOST: usize = 100_000_000;
    let mut answer = Answer::get(&address.to_string(), known, 10, Duration::from_secs(120))?;
    let version = answer.version();
    match answer.status()? {
        304 => return Ok(Download::Unchanged),
        200..=299 => {}
        status => return Err(io::Error::other(format!("the server answers with error {status}"))),
    }
    let (mut bytes, mut buffer) = (Vec::new(), vec![0; 256 * 1024]);
    loop {
        match answer.read(&mut buffer)? {
            0 => return Ok(Download::New { text: String::from_utf8_lossy(&bytes).into_owned(), version }),
            length => bytes.extend(&buffer[..length]),
        }
        if bytes.len() > MOST {
            return Err(io::Error::other("the list is too large"));
        }
    }
}

/// What a server answers. Rust closes the parts in this order.
struct Answer {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    end: Instant,
}

impl Answer {
    /// Follows so many addresses that the servers name instead. It has so much time until the last byte.
    fn get(address: &str, known: Option<&str>, redirects: u32, time: Duration) -> io::Result<Self> {
        let end = Instant::now() + time;
        let (host, port, path) = parts(address).ok_or(ErrorKind::InvalidInput)?;
        let (agent, host, path, verb) = (wide(AGENT), wide(host), wide(path), wide("GET"));
        let header: Vec<u16> =
            known.map_or(Vec::new(), |version| format!("If-None-Match: {version}").encode_utf16().collect());
        let (none, nothing) = (ptr::null(), ptr::null());
        // SAFETY: all texts end with a 0 or have the stated length, and outlive the calls.
        unsafe {
            let session = Handle::of(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0))?;
            let wait = time.as_millis() as i32;
            check(WinHttpSetTimeouts(session.0, wait, wait, wait, wait))?;
            let connection = Handle::of(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
            let (verb, path, secure) = (verb.as_ptr(), path.as_ptr(), WINHTTP_FLAG_SECURE);
            let request = Handle::of(WinHttpOpenRequest(connection.0, verb, path, none, none, nothing, secure))?;
            request.set(
                WINHTTP_OPTION_DECOMPRESSION,
                WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
            )?;
            request.set(WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS, redirects)?;
            let line = if header.is_empty() { ptr::null() } else { header.as_ptr() };
            check(WinHttpSendRequest(request.0, line, header.len() as u32, ptr::null(), 0, 0, 0))?;
            check(WinHttpReceiveResponse(request.0, ptr::null_mut()))?;
            Ok(Self { request, _connection: connection, _session: session, end })
        }
    }

    fn status(&self) -> io::Result<u32> {
        let (mut status, mut length) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let buffer = (&raw mut status).cast();
        // SAFETY: the buffer has the stated length.
        check(unsafe { WinHttpQueryHeaders(self.request.0, what, ptr::null(), buffer, &mut length, ptr::null_mut()) })?;
        Ok(status)
    }

    /// The server's name for this version.
    fn version(&self) -> Option<String> {
        let mut text = [0u16; 512];
        let mut length = size_of_val(&text) as u32;
        let (request, buffer) = (self.request.0, text.as_mut_ptr().cast());
        // SAFETY: the buffer has the stated length, in bytes.
        let result = unsafe {
            WinHttpQueryHeaders(request, WINHTTP_QUERY_ETAG, ptr::null(), buffer, &mut length, ptr::null_mut())
        };
        (result != 0).then(|| String::from_utf16_lossy(&text[..length as usize / 2]))
    }

    /// 0 at the end.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if Instant::now() > self.end {
            return Err(problem(ERROR_WINHTTP_TIMEOUT));
        }
        let mut length = 0;
        // SAFETY: the buffer has the stated length.
        check(unsafe {
            WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut length)
        })?;
        Ok(length as usize)
    }
}

/// The host, the port and the rest of an address with HTTPS.
fn parts(address: &str) -> Option<(&str, u16, &str)> {
    let rest = address.strip_prefix("https://")?;
    let (place, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    match place.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => Some((host, port.parse().ok()?, path)),
        _ => Some((place, 443, path)),
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn of(handle: *mut c_void) -> io::Result<Self> {
        if handle.is_null() { Err(last_problem()) } else { Ok(Self(handle)) }
    }

    fn set(&self, option: u32, value: u32) -> io::Result<()> {
        // SAFETY: the value outlives the call, and has the stated length.
        check(unsafe { WinHttpSetOption(self.0, option, (&raw const value).cast(), size_of::<u32>() as u32) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and is closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(last_problem()) } else { Ok(()) }
}

fn last_problem() -> io::Error {
    problem(io::Error::last_os_error().raw_os_error().unwrap_or_default().cast_unsigned())
}

/// Windows has no text for these errors.
fn problem(code: u32) -> io::Error {
    let (kind, text) = match code {
        ERROR_WINHTTP_TIMEOUT => (ErrorKind::TimedOut, "it takes too long"),
        ERROR_WINHTTP_NAME_NOT_RESOLVED => (ErrorKind::NotFound, "nobody knows its address"),
        ERROR_WINHTTP_CANNOT_CONNECT => (ErrorKind::ConnectionRefused, "nothing answers there"),
        ERROR_WINHTTP_CONNECTION_ERROR => (ErrorKind::ConnectionAborted, "the connection has ended"),
        ERROR_WINHTTP_SECURE_FAILURE => (ErrorKind::InvalidData, "its certificate isn’t valid"),
        ERROR_WINHTTP_REDIRECT_FAILED => (ErrorKind::Other, "it leads to too many other addresses"),
        code => return io::Error::other(format!("error {code} of Windows")),
    };
    io::Error::new(kind, text)
}
