//! TLS as Windows does it (Schannel), with the certificates that this PC trusts.

use std::io::{self, ErrorKind};
use std::mem;
use std::ptr;
use std::slice;
use std::sync::Mutex;

use doorman_network::windows::wide;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex, split};
use tokio::net::TcpStream;
use windows_sys::Win32::Foundation::{
    CRYPT_E_REVOKED, SEC_E_CERT_EXPIRED, SEC_E_CERT_UNKNOWN, SEC_E_INCOMPLETE_MESSAGE, SEC_E_OK, SEC_E_UNTRUSTED_ROOT,
    SEC_E_WRONG_PRINCIPAL, SEC_I_CONTEXT_EXPIRED, SEC_I_CONTINUE_NEEDED, SEC_I_INCOMPLETE_CREDENTIALS,
    SEC_I_RENEGOTIATE,
};
use windows_sys::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, ApplyControlToken, DecryptMessage, DeleteSecurityContext, EncryptMessage,
    FreeContextBuffer, FreeCredentialsHandle, ISC_REQ_ALLOCATE_MEMORY, ISC_REQ_CONFIDENTIALITY, ISC_REQ_REPLAY_DETECT,
    ISC_REQ_SEQUENCE_DETECT, ISC_REQ_STREAM, ISC_REQ_USE_SUPPLIED_CREDS, InitializeSecurityContextW,
    QueryContextAttributesW, SCH_CRED_AUTO_CRED_VALIDATION, SCH_CRED_NO_DEFAULT_CREDS, SCH_CREDENTIALS,
    SCH_CREDENTIALS_VERSION, SCH_USE_STRONG_CRYPTO, SCHANNEL_SHUTDOWN, SECBUFFER_DATA, SECBUFFER_EMPTY,
    SECBUFFER_EXTRA, SECBUFFER_STREAM_HEADER, SECBUFFER_STREAM_TRAILER, SECBUFFER_TOKEN, SECBUFFER_VERSION,
    SECPKG_ATTR_STREAM_SIZES, SECPKG_CRED_OUTBOUND, SecBuffer, SecBufferDesc, SecPkgContext_StreamSizes, UNISP_NAME_W,
};
use windows_sys::Win32::Security::Credentials::SecHandle;

/// What the data can wait in, in each direction.
const BUFFER: usize = 64 * 1024;
const PORTION: usize = 16 * 1024;
const REQUIREMENTS: u32 = ISC_REQ_ALLOCATE_MEMORY
    | ISC_REQ_CONFIDENTIALITY
    | ISC_REQ_REPLAY_DETECT
    | ISC_REQ_SEQUENCE_DETECT
    | ISC_REQ_STREAM;

/// Speaks TLS with a server, whose certificate has to be for this name.
pub async fn connect(mut server: TcpStream, name: &str) -> io::Result<DuplexStream> {
    let mut session = Session::new(name)?;
    let mut received = Vec::with_capacity(PORTION);
    loop {
        let step = session.shake_hands(&mut received)?;
        if let Step::Send(bytes) = &step {
            server.write_all(bytes).await?;
        }
        if session.is_ready() {
            break;
        }
        if matches!(step, Step::More) || received.is_empty() {
            read_more(&mut server, &mut received).await?;
        }
    }
    let (ours, theirs) = duplex(BUFFER);
    tokio::spawn(serve(session, server, received, theirs));
    Ok(ours)
}

async fn read_more(from: &mut (impl AsyncReadExt + Unpin), received: &mut Vec<u8>) -> io::Result<()> {
    received.reserve(PORTION);
    if from.read_buf(received).await? == 0 { Err(ErrorKind::UnexpectedEof.into()) } else { Ok(()) }
}

/// Passes the data on in both directions, until both have ended.
async fn serve(session: Session, server: TcpStream, mut received: Vec<u8>, app: DuplexStream) {
    let ((mut from_app, mut to_app), (mut from_server, to_server)) = (split(app), server.into_split());
    // Either direction can have to send something.
    let (session, to_server) = (Mutex::new(session), tokio::sync::Mutex::new(to_server));
    let sending = async {
        let mut buffer = vec![0; PORTION];
        loop {
            let length = from_app.read(&mut buffer).await?;
            if length == 0 {
                let end = session.lock().unwrap().end()?;
                let mut to_server = to_server.lock().await;
                to_server.write_all(&end).await?;
                return to_server.shutdown().await;
            }
            let encrypted = session.lock().unwrap().encrypt(&buffer[..length])?;
            to_server.lock().await.write_all(&encrypted).await?;
        }
    };
    let receiving = async {
        loop {
            let step = session.lock().unwrap().decrypt(&mut received)?;
            match step {
                Step::Data(data) => to_app.write_all(&data).await?,
                Step::Send(bytes) => to_server.lock().await.write_all(&bytes).await?,
                Step::More => read_more(&mut from_server, &mut received).await?,
                Step::End => return to_app.shutdown().await,
            }
        }
    };
    let _: io::Result<_> = tokio::try_join!(sending, receiving);
}

enum Step {
    /// For the app.
    Data(Vec<u8>),
    /// For the server.
    Send(Vec<u8>),
    /// The rest hasn't come yet.
    More,
    End,
}

struct Session {
    credentials: SecHandle,
    /// None before the first message.
    context: Option<SecHandle>,
    name: Vec<u16>,
    /// How large the parts of a message are. None until both sides have agreed on the keys.
    sizes: Option<SecPkgContext_StreamSizes>,
}

// SAFETY: Windows allows its use from any thread, and a lock keeps them apart.
unsafe impl Send for Session {}

impl Session {
    fn new(name: &str) -> io::Result<Self> {
        let mut credentials = NO_HANDLE;
        // SAFETY: all zeros are valid in the options, which outlive the call. Windows fills the handle.
        let result = unsafe {
            let mut options: SCH_CREDENTIALS = mem::zeroed();
            options.dwVersion = SCH_CREDENTIALS_VERSION;
            options.dwFlags = SCH_CRED_AUTO_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_USE_STRONG_CRYPTO;
            AcquireCredentialsHandleW(
                ptr::null(),
                UNISP_NAME_W,
                SECPKG_CRED_OUTBOUND,
                ptr::null(),
                (&raw const options).cast(),
                None,
                ptr::null(),
                &mut credentials,
                ptr::null_mut(),
            )
        };
        if result != SEC_E_OK {
            return Err(problem(result));
        }
        Ok(Self { credentials, context: None, name: wide(name), sizes: None })
    }

    fn is_ready(&self) -> bool {
        self.sizes.is_some()
    }

    /// Reads a message of the server, and says what to answer. Removes from the bytes what it has read.
    fn shake_hands(&mut self, received: &mut Vec<u8>) -> io::Result<Step> {
        let (mut result, mut answer) = self.step(received, 0)?;
        if result == SEC_I_INCOMPLETE_CREDENTIALS {
            (result, answer) = self.step(received, ISC_REQ_USE_SUPPLIED_CREDS)?; // the server would like to know who we are
        }
        match result {
            SEC_E_INCOMPLETE_MESSAGE => return Ok(Step::More),
            SEC_I_CONTINUE_NEEDED => {}
            _ => self.sizes = Some(self.read_sizes()?),
        }
        Ok(Step::Send(answer))
    }

    fn step(&mut self, received: &mut Vec<u8>, more: u32) -> io::Result<(i32, Vec<u8>)> {
        let mut input = [
            buffer(SECBUFFER_TOKEN, received.as_mut_ptr(), received.len()),
            buffer(SECBUFFER_EMPTY, ptr::null_mut(), 0),
        ];
        let mut output = [buffer(SECBUFFER_TOKEN, ptr::null_mut(), 0)];
        let (input_list, mut output_list) = (list(&mut input), list(&mut output));
        let (mut context, mut attributes) = (self.context.unwrap_or(NO_HANDLE), 0);
        let is_first = self.context.is_none();
        // SAFETY: the buffers have the stated lengths and outlive the call. Windows gets the memory of its answer back.
        unsafe {
            let result = InitializeSecurityContextW(
                &self.credentials,
                self.context.as_ref().map_or(ptr::null(), ptr::from_ref),
                self.name.as_ptr(),
                REQUIREMENTS | more,
                0,
                0,
                if is_first { ptr::null() } else { &raw const input_list },
                0,
                &mut context,
                &mut output_list,
                &mut attributes,
                ptr::null_mut(),
            );
            if result >= 0 && is_first {
                self.context = Some(context);
            }
            let answer = bytes(&output[0]).to_vec();
            if !output[0].pvBuffer.is_null() {
                FreeContextBuffer(output[0].pvBuffer);
            }
            match result {
                SEC_E_INCOMPLETE_MESSAGE | SEC_I_INCOMPLETE_CREDENTIALS => {}
                _ if result < 0 => return Err(problem(result)),
                _ if !is_first => keep_rest(received, &input),
                _ => {}
            }
            Ok((result, answer))
        }
    }

    fn read_sizes(&self) -> io::Result<SecPkgContext_StreamSizes> {
        let context = self.context.as_ref().ok_or(ErrorKind::NotConnected)?;
        // SAFETY: all zeros are valid in the sizes, which Windows fills.
        unsafe {
            let mut sizes: SecPkgContext_StreamSizes = mem::zeroed();
            match QueryContextAttributesW(context, SECPKG_ATTR_STREAM_SIZES, (&raw mut sizes).cast()) {
                SEC_E_OK => Ok(sizes),
                error => Err(problem(error)),
            }
        }
    }

    fn encrypt(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
        let (Some(context), Some(sizes)) = (&self.context, &self.sizes) else {
            return Err(ErrorKind::NotConnected.into());
        };
        let (header, trailer) = (sizes.cbHeader as usize, sizes.cbTrailer as usize);
        let mut encrypted = Vec::new();
        for part in data.chunks(sizes.cbMaximumMessage as usize) {
            let mut message = [&vec![0; header][..], part, &vec![0; trailer]].concat();
            let start = message.as_mut_ptr();
            // SAFETY: the three parts are within the message, one behind the other.
            let mut buffers = unsafe {
                [
                    buffer(SECBUFFER_STREAM_HEADER, start, header),
                    buffer(SECBUFFER_DATA, start.add(header), part.len()),
                    buffer(SECBUFFER_STREAM_TRAILER, start.add(header + part.len()), trailer),
                    buffer(SECBUFFER_EMPTY, ptr::null_mut(), 0),
                ]
            };
            // SAFETY: the buffers have the stated lengths, and outlive the call.
            let result = unsafe { EncryptMessage(context, 0, &list(&mut buffers), 0) };
            if result != SEC_E_OK {
                return Err(problem(result));
            }
            message.truncate(buffers[..3].iter().map(|buffer| buffer.cbBuffer as usize).sum());
            encrypted.extend(message);
        }
        Ok(encrypted)
    }

    /// Removes from the bytes what it has read.
    fn decrypt(&mut self, received: &mut Vec<u8>) -> io::Result<Step> {
        if received.is_empty() {
            return Ok(Step::More);
        }
        let context = self.context.as_ref().ok_or(ErrorKind::NotConnected)?;
        let nothing = || buffer(SECBUFFER_EMPTY, ptr::null_mut(), 0);
        let whole = buffer(SECBUFFER_DATA, received.as_mut_ptr(), received.len());
        let mut buffers = [whole, nothing(), nothing(), nothing()];
        // SAFETY: the buffer has the stated length and outlives the call. Afterwards, the others are parts of it.
        let (result, data) = unsafe {
            let result = DecryptMessage(context, &list(&mut buffers), 0, ptr::null_mut());
            let data = buffers.iter().skip(1).find(|buffer| buffer.BufferType == SECBUFFER_DATA);
            (result, data.map(|data| bytes(data).to_vec()).unwrap_or_default())
        };
        match result {
            SEC_E_INCOMPLETE_MESSAGE => return Ok(Step::More),
            SEC_E_OK | SEC_I_CONTEXT_EXPIRED | SEC_I_RENEGOTIATE => keep_rest(received, &buffers),
            error => return Err(problem(error)),
        }
        match result {
            SEC_I_CONTEXT_EXPIRED => Ok(Step::End),
            // The server has something about the keys, such as new ones.
            SEC_I_RENEGOTIATE => self.shake_hands(received),
            _ => Ok(Step::Data(data)),
        }
    }

    /// What tells the server that nothing more comes.
    fn end(&mut self) -> io::Result<Vec<u8>> {
        let context = self.context.as_ref().ok_or(ErrorKind::NotConnected)?;
        let mut shutdown = SCHANNEL_SHUTDOWN.to_ne_bytes();
        let mut buffers = [buffer(SECBUFFER_TOKEN, shutdown.as_mut_ptr(), shutdown.len())];
        // SAFETY: the buffer has the stated length, and outlives the call.
        let result = unsafe { ApplyControlToken(context, &list(&mut buffers)) };
        if result != SEC_E_OK {
            return Err(problem(result));
        }
        self.step(&mut Vec::new(), 0).map(|(_, bytes)| bytes)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: both are open, and are closed once.
        unsafe {
            if let Some(context) = &self.context {
                DeleteSecurityContext(context);
            }
            FreeCredentialsHandle(&self.credentials);
        }
    }
}

const NO_HANDLE: SecHandle = SecHandle { dwLower: 0, dwUpper: 0 };

fn buffer(kind: u32, start: *mut u8, length: usize) -> SecBuffer {
    SecBuffer { cbBuffer: length as u32, BufferType: kind, pvBuffer: start.cast() }
}

fn list(buffers: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: buffers.len() as u32, pBuffers: buffers.as_mut_ptr() }
}

/// # Safety
/// The buffer has to be there with the length that it says, or be null.
unsafe fn bytes(buffer: &SecBuffer) -> &[u8] {
    if buffer.pvBuffer.is_null() {
        return &[];
    }
    // SAFETY: the caller guarantees it.
    unsafe { slice::from_raw_parts(buffer.pvBuffer.cast(), buffer.cbBuffer as usize) }
}

/// Windows says how many bytes at the end belong to the next message.
fn keep_rest(received: &mut Vec<u8>, buffers: &[SecBuffer]) {
    let rest = buffers.iter().find(|buffer| buffer.BufferType == SECBUFFER_EXTRA);
    received.drain(..received.len() - rest.map_or(0, |rest| rest.cbBuffer as usize));
}

fn problem(code: i32) -> io::Error {
    const CERTIFICATE: [i32; 5] =
        [SEC_E_CERT_EXPIRED, SEC_E_CERT_UNKNOWN, SEC_E_UNTRUSTED_ROOT, SEC_E_WRONG_PRINCIPAL, CRYPT_E_REVOKED];
    if CERTIFICATE.contains(&code) {
        return io::Error::new(ErrorKind::InvalidData, "its certificate isn’t valid");
    }
    io::Error::other(format!("no TLS with it (error {:x})", code.cast_unsigned()))
}
