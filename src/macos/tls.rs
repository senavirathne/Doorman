//! TLS as macOS does it, through its Network framework, with the certificates that this Mac trusts.

use std::ffi::{CString, c_char, c_int, c_void};
use std::future::Future;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::sync::Mutex;

use block2::{Block, RcBlock};
use dispatch2::{DispatchData, DispatchQueue, DispatchQueueAttr};
use objc2::runtime::Bool;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex, split};
use tokio::sync::oneshot;

/// What the data can wait in, in each direction.
const BUFFER: usize = 64 * 1024;
const PORTION: usize = 16 * 1024;

/// One of the framework's objects.
type Object = *mut c_void;

type Configure = Block<dyn Fn(Object)>;
type ErrorHandler = Block<dyn Fn(Object)>;
type StateHandler = Block<dyn Fn(c_int, Object)>;
type DataHandler = Block<dyn Fn(*const DispatchData, Object, Bool, Object)>;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    static _nw_parameters_configure_protocol_default_configuration: *const Configure;
    static _nw_content_context_default_message: Object;
    static _nw_content_context_final_send: Object;

    fn nw_connection_cancel(connection: Object);
    fn nw_connection_create(endpoint: Object, parameters: Object) -> Object;
    fn nw_connection_receive(connection: Object, minimum: u32, maximum: u32, handler: &DataHandler);
    fn nw_connection_send(
        connection: Object,
        data: *const DispatchData,
        context: Object,
        is_complete: bool,
        handler: &ErrorHandler,
    );
    fn nw_connection_set_queue(connection: Object, queue: &DispatchQueue);
    fn nw_connection_set_state_changed_handler(connection: Object, handler: &StateHandler);
    fn nw_connection_start(connection: Object);
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Object;
    fn nw_error_get_error_code(error: Object) -> c_int;
    fn nw_error_get_error_domain(error: Object) -> c_int;
    fn nw_parameters_create_secure_tcp(tls: &Configure, tcp: *const Configure) -> Object;
    fn nw_parameters_set_prefer_no_proxy(parameters: Object, prefer_no_proxy: bool);
    fn nw_release(object: Object);
    fn nw_tls_copy_sec_protocol_options(options: Object) -> Object;
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn sec_protocol_options_set_tls_server_name(options: Object, name: *const c_char);
}

/// Connects to a server, whose certificate has to be for this name.
pub async fn connect(address: SocketAddr, name: &str) -> io::Result<DuplexStream> {
    let (connection, is_ready) = Connection::open(address, name)?;
    answer(is_ready).await?;
    let (ours, theirs) = duplex(BUFFER);
    tokio::spawn(connection.serve(theirs));
    Ok(ours)
}

struct Connection(Object);

// SAFETY: the framework's connections may be used from any thread.
unsafe impl Send for Connection {}
// SAFETY: as above.
unsafe impl Sync for Connection {}

impl Connection {
    /// Begins to connect, and tells later whether that has worked.
    fn open(address: SocketAddr, name: &str) -> io::Result<(Self, oneshot::Receiver<io::Result<()>>)> {
        const WAITING: c_int = 1; // such as for a server that has refused the connection
        const READY: c_int = 3;
        const FAILED: c_int = 4;
        let text = |text: &str| CString::new(text).map_err(|_| io::Error::from(ErrorKind::InvalidInput));
        let (host, port) = (text(&address.ip().to_string())?, text(&address.port().to_string())?);
        let name = text(name)?;
        let use_name = RcBlock::new(move |options: Object| {
            // SAFETY: the framework calls this with the options for TLS. The name ends with a zero byte.
            unsafe {
                let options = nw_tls_copy_sec_protocol_options(options);
                sec_protocol_options_set_tls_server_name(options, name.as_ptr());
                nw_release(options);
            }
        });
        let (tell, is_ready) = answer_later();
        let note_state = RcBlock::new(move |state: c_int, error: Object| match state {
            READY => tell(Ok(())),
            // SAFETY: the error is there while this runs.
            WAITING | FAILED => tell(Err(unsafe { read_error(error) })),
            _ => {}
        });
        let queue = DispatchQueue::new("com.local.doorman.tls", DispatchQueueAttr::SERIAL);
        // SAFETY: the texts end with a zero byte. The framework keeps what it needs of the objects and blocks.
        unsafe {
            let endpoint = nw_endpoint_create_host(host.as_ptr(), port.as_ptr());
            let parameters =
                nw_parameters_create_secure_tcp(&use_name, _nw_parameters_configure_protocol_default_configuration);
            nw_parameters_set_prefer_no_proxy(parameters, true); // the one in System Settings can lead back to Doorman
            let connection = Self(nw_connection_create(endpoint, parameters));
            nw_release(endpoint);
            nw_release(parameters);
            nw_connection_set_queue(connection.0, &queue);
            nw_connection_set_state_changed_handler(connection.0, &note_state);
            nw_connection_start(connection.0);
            Ok((connection, is_ready))
        }
    }

    /// Passes the data on in both directions, until both have ended.
    async fn serve(self, stream: DuplexStream) {
        let (mut from, mut to) = split(stream);
        let sending = async {
            let mut buffer = vec![0; PORTION];
            loop {
                let length = from.read(&mut buffer).await?;
                self.send(&buffer[..length]).await?;
                if length == 0 {
                    return Ok(());
                }
            }
        };
        let receiving = async {
            loop {
                let (data, is_end) = self.receive().await?;
                to.write_all(&data).await?;
                if is_end {
                    return to.shutdown().await;
                }
            }
        };
        let _: io::Result<_> = tokio::try_join!(sending, receiving);
    }

    /// Nothing stands for the end of the data.
    fn send(&self, bytes: &[u8]) -> impl Future<Output = io::Result<()>> + use<> {
        let (tell, is_sent) = answer_later();
        // SAFETY: the error is there while this runs, if there is one.
        let note = RcBlock::new(move |error: Object| {
            tell(if error.is_null() { Ok(()) } else { Err(unsafe { read_error(error) }) });
        });
        let data = DispatchData::from_bytes(bytes);
        // SAFETY: the framework keeps the data and the block for as long as it needs them.
        unsafe {
            if bytes.is_empty() {
                nw_connection_send(self.0, std::ptr::null(), _nw_content_context_final_send, true, &note);
            } else {
                nw_connection_send(self.0, &raw const *data, _nw_content_context_default_message, false, &note);
            }
        }
        answer(is_sent)
    }

    /// The next data, and whether it is the last.
    fn receive(&self) -> impl Future<Output = io::Result<(Vec<u8>, bool)>> + use<> {
        let (tell, data) = answer_later();
        let note = RcBlock::new(move |data: *const DispatchData, _: Object, is_complete: Bool, error: Object| {
            // SAFETY: both are there while this runs, if there are any.
            let (data, error) = unsafe {
                let data = data.as_ref().map(DispatchData::to_vec).unwrap_or_default();
                (data, (!error.is_null()).then(|| read_error(error)))
            };
            tell(match error {
                Some(error) if data.is_empty() && error.raw_os_error() != Some(libc::ENODATA) => Err(error),
                error => Ok((data, is_complete.as_bool() || error.is_some())),
            });
        });
        // SAFETY: the framework keeps the block until it has called it.
        unsafe { nw_connection_receive(self.0, 1, PORTION as u32, &note) };
        answer(data)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: nothing here uses the connection after this. The framework keeps it until it has ended.
        unsafe {
            nw_connection_cancel(self.0);
            nw_release(self.0);
        }
    }
}

/// The framework calls its blocks from a thread of its own. The first answer counts.
fn answer_later<T>() -> (impl Fn(T), oneshot::Receiver<T>) {
    let (sender, receiver) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let tell = move |answer| {
        if let Some(sender) = sender.lock().unwrap().take() {
            let _ = sender.send(answer); // it's fine if nobody waits any more
        }
    };
    (tell, receiver)
}

async fn answer<T>(receiver: oneshot::Receiver<io::Result<T>>) -> io::Result<T> {
    receiver.await.unwrap_or_else(|_| Err(ErrorKind::ConnectionAborted.into()))
}

/// # Safety
/// It must be null, or one of the framework's errors.
unsafe fn read_error(error: Object) -> io::Error {
    const POSIX: c_int = 1;
    const DNS: c_int = 2;
    const TLS: c_int = 3;
    if error.is_null() {
        return ErrorKind::ConnectionAborted.into();
    }
    // SAFETY: the caller guarantees it.
    let (domain, code) = unsafe { (nw_error_get_error_domain(error), nw_error_get_error_code(error)) };
    match (domain, code) {
        (POSIX, code) => io::Error::from_raw_os_error(code),
        (DNS, _) => io::Error::new(ErrorKind::NotFound, "nobody knows its address"),
        (TLS, -9815..=-9807 | -9843) => io::Error::new(ErrorKind::InvalidData, "its certificate isn’t valid"),
        (TLS, code) => io::Error::other(format!("no TLS with it (error {code})")),
        (domain, code) => io::Error::other(format!("error {code} of kind {domain}")),
    }
}
