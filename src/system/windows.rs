//! For Windows.

use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::iter;
use std::mem;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::sync::LazyLock;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
use tokio::runtime::{Builder, Runtime};
use tokio::time::{Instant, sleep, timeout};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_BUSY, ERROR_SUCCESS, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree, S_OK,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::ProcessPrng;
use windows_sys::Win32::Security::{
    GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows_sys::Win32::System::Pipes::GetNamedPipeClientSessionId;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::SystemServices::IO_REPARSE_TAG_APPEXECLINK;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};
use windows_sys::core::{BOOL, PCWSTR};
use windows_sys::w;

use crate::{Day, Moment};

pub(crate) use std::os::windows::fs::symlink_file as link;
pub use tokio::net::windows::named_pipe::NamedPipeServer as LocalClient;

/// Where the menu bar app and the command line tool find the firewall.
pub const ACTIVITY_SOCKET: &str = "Doorman";

/// The rules in force. Only administrators may change them, so an app can't allow itself. All that someone sets up is next to
/// them.
pub fn rules_path() -> PathBuf {
    folder().join("doorman.rules")
}

/// The data use, the log of connections and the like go into this folder.
pub fn records_path() -> PathBuf {
    folder().join("records")
}

/// Where the firewall writes what went wrong.
pub fn problems_path() -> PathBuf {
    records_path().join("problems.log")
}

/// The table of countries, which comes with the program.
pub fn countries_path() -> PathBuf {
    env::current_exe().unwrap_or_default().with_file_name("countries")
}

/// Mostly `C:\ProgramData\Doorman`. The variable of that name doesn't count, because everyone can change it for programs that
/// they start.
fn folder() -> PathBuf {
    static FOLDER: LazyLock<PathBuf> = LazyLock::new(|| {
        let mut path = ptr::null_mut();
        // SAFETY: Windows hands over a text that ends with a 0, and takes it back once.
        unsafe {
            let result = SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, ptr::null_mut(), &mut path);
            let length = if result == S_OK { (0..).take_while(|&at| *path.add(at) != 0).count() } else { 0 };
            let known = (length > 0).then(|| OsString::from_wide(slice::from_raw_parts(path, length)));
            CoTaskMemFree(path.cast());
            PathBuf::from(known.unwrap_or(r"C:\ProgramData".into())).join("Doorman")
        }
    });
    FOLDER.clone()
}

/// Several programs can come at the same moment, and there is only one free place at a time.
const LONGEST_QUEUE: Duration = Duration::from_secs(5);

pub struct LocalStream {
    pipe: NamedPipeClient,
    /// Waits for the pipe, which has no other way to give up after some time.
    runtime: Runtime,
    patience: Duration,
}

impl LocalStream {
    pub fn connect(socket: impl AsRef<Path>) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let name = pipe(socket.as_ref());
        let pipe = runtime.block_on(async {
            let end = Instant::now() + LONGEST_QUEUE;
            loop {
                match ClientOptions::new().open(&name) {
                    Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < end => {
                        sleep(Duration::from_millis(5)).await;
                    }
                    result => return result,
                }
            }
        })?;
        Ok(Self { pipe, runtime, patience: Duration::MAX })
    }

    pub fn set_read_timeout(&mut self, time: Option<Duration>) -> io::Result<()> {
        self.patience = time.unwrap_or(Duration::MAX);
        Ok(())
    }
}

impl Read for LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.runtime.block_on(async { timeout(self.patience, self.pipe.read(buffer)).await? })
    }
}

impl Write for LocalStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.runtime.block_on(self.pipe.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct LocalListener {
    name: String,
    /// The place for the next program. There always is one, so that nobody else can take the name.
    free: NamedPipeServer,
}

impl LocalListener {
    /// Fails if somebody has this name already.
    pub fn bind(socket: impl AsRef<Path>) -> io::Result<Self> {
        let name = pipe(socket.as_ref());
        let free = ServerOptions::new().first_pipe_instance(true).create(&name)?;
        Ok(Self { name, free })
    }

    pub async fn accept(&mut self) -> io::Result<LocalClient> {
        self.free.connect().await?;
        let next = ServerOptions::new().create(&self.name)?;
        Ok(mem::replace(&mut self.free, next))
    }
}

/// Pipes are all in one folder, and have no others in it.
fn pipe(socket: &Path) -> String {
    format!(r"\\.\pipe\{}", socket.display().to_string().replace('\\', "/"))
}

/// The number of the session of the user whose program asks. That is where Windows can show them something.
pub(crate) fn user_of(client: &LocalClient) -> io::Result<u32> {
    let mut session = 0;
    // SAFETY: the pipe is open, and Windows fills the number.
    check(unsafe { GetNamedPipeClientSessionId(client.as_raw_handle(), &mut session) })?;
    Ok(session)
}

pub(crate) fn local_time() -> Moment {
    // SAFETY: the result outlives the call, and all zeros are valid in it.
    let now = unsafe {
        let mut now = mem::zeroed();
        GetLocalTime(&mut now);
        now
    };
    let day = Day { year: now.wYear, month: now.wMonth as u8, day: now.wDay as u8 };
    Moment { day, hour: now.wHour as u8, minute: now.wMinute as u8, second: now.wSecond as u8 }
}

/// Bytes that nobody can guess.
pub(crate) fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    // SAFETY: the buffer has the stated length. Windows always has random numbers.
    unsafe { ProcessPrng(bytes.as_mut_ptr(), LENGTH) };
    bytes
}

/// A new file that only its owner and administrators can read. It fails if there is one.
pub fn create_private(file: &Path) -> io::Result<File> {
    // Its owner (OW), Windows itself (SY) and administrators (BA) may do everything. The folder adds nobody (P).
    let rights = w!("D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)");
    let path: Vec<u16> = file.as_os_str().encode_wide().chain(iter::once(0)).collect();
    let mut descriptor = ptr::null_mut();
    // SAFETY: both texts end with a 0 and outlive the calls, and so do the rights. Each handle has one owner.
    unsafe {
        let (version, size) = (SDDL_REVISION_1, ptr::null_mut());
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(rights, version, &mut descriptor, size))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let new = CreateFileW(
            path.as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        let result =
            if new == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(File::from_raw_handle(new)) };
        LocalFree(descriptor);
        result
    }
}

/// A program from the Store has a stand-in in the folder `Microsoft\\WindowsApps` of each user, which has a name that is easy to
/// type. It says where the program is.
pub(crate) fn program_behind(stand_in: &Path) -> Option<PathBuf> {
    const KIND: u32 = IO_REPARSE_TAG_APPEXECLINK;
    const HEADER: usize = 12; // the kind, the length, and a version of its format
    let options = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    let file = File::options().read(true).custom_flags(options).open(stand_in).ok()?;
    let (mut data, mut length) = (vec![0u8; 16 * 1024], 0);
    let (buffer, size, none) = (data.as_mut_ptr().cast(), data.len() as u32, ptr::null_mut());
    // SAFETY: the buffer has the stated size, and the file is open.
    let result = unsafe {
        DeviceIoControl(file.as_raw_handle(), FSCTL_GET_REPARSE_POINT, none, 0, buffer, size, &mut length, none.cast())
    };
    data.truncate(length as usize);
    if result == 0 || data.first_chunk().copied().map(u32::from_le_bytes) != Some(KIND) {
        return None;
    }
    // The package, its app, and the path of the program, each with a 0 at the end
    let letters: Vec<u16> = data.get(HEADER..)?.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect();
    let path = OsString::from_wide(letters.split(|&letter| letter == 0).nth(2)?);
    (!path.is_empty()).then(|| path.into())
}

/// Such as `Windows 11 Pro 24H2, Intel/AMD`.
pub(crate) fn this_system() -> String {
    const FIRST_WINDOWS_11: u32 = 22000;
    let [name, release, build] = [w!("ProductName"), w!("DisplayVersion"), w!("CurrentBuild")].map(about_windows);
    // In this place, Windows 11 has kept the name of the one before.
    let is_newer = build.parse().is_ok_and(|build: u32| build >= FIRST_WINDOWS_11);
    let name = if is_newer { name.replace("Windows 10", "Windows 11") } else { name };
    let chip = if cfg!(target_arch = "aarch64") { "ARM" } else { "Intel/AMD" };
    format!("{}, {chip}", format!("{name} {release}").trim())
}

fn about_windows(value: PCWSTR) -> String {
    const PLACE: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let mut text = [0u16; 128];
    let mut length = size_of_val(&text) as u32;
    let (buffer, kind) = (text.as_mut_ptr().cast(), ptr::null_mut());
    // SAFETY: the buffer has the stated length, in bytes.
    let result = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PLACE, value, RRF_RT_REG_SZ, kind, buffer, &mut length) };
    let text = if result == ERROR_SUCCESS { text.split(|&letter| letter == 0).next() } else { None };
    String::from_utf16_lossy(text.unwrap_or_default())
}

/// Whether this program works for somebody else than the person at the screen. On Windows, an administrator is still the same
/// person.
pub fn is_other_user() -> bool {
    false
}

/// Whether this program may do everything itself, because someone has started it as an administrator.
pub fn is_root() -> bool {
    let (mut token, mut elevation, mut length) = (ptr::null_mut(), TOKEN_ELEVATION { TokenIsElevated: 0 }, 0);
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: the buffer has the stated size, and the token gets closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let result = GetTokenInformation(token, TokenElevation, (&raw mut elevation).cast(), size, &mut length);
        CloseHandle(token);
        result != 0 && elevation.TokenIsElevated != 0
    }
}

/// Reads a line from the keyboard, without showing it. Fails if nobody is at one.
pub fn read_hidden(prompt: &str) -> io::Result<String> {
    let (mut line, mut mode) = (String::new(), 0);
    // SAFETY: Windows fills the mode.
    let console = unsafe {
        let console = GetStdHandle(STD_INPUT_HANDLE);
        check(GetConsoleMode(console, &mut mode))?;
        console
    };
    eprint!("{prompt}");
    // SAFETY: the console stays open as long as the program runs.
    check(unsafe { SetConsoleMode(console, mode & !ENABLE_ECHO_INPUT) })?;
    let result = io::stdin().read_line(&mut line);
    // SAFETY: as above.
    check(unsafe { SetConsoleMode(console, mode) })?;
    eprintln!();
    result.map(|_| line.trim_end_matches(['\r', '\n']).to_string())
}

fn check(result: BOOL) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
