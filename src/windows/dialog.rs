//! Dialogs on the desktop of a person. The firewall is a service, which has no desktop. So a small program of Doorman's own
//! shows them there.

use std::ffi::c_void;
use std::io::{self, BufRead, BufReader, PipeWriter, Write};
use std::mem;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::slice;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TOKEN_ALL_ACCESS, TokenPrimary, TokenSessionId,
};
use windows_sys::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSEnumerateSessionsW,
    WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessAsUserW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetCurrentProcess, GetCurrentProcessId, InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute,
};

/// It is next to the firewall, where only administrators can replace it.
const PROGRAM: &str = "doorman-approval.exe";
const TIME_BETWEEN_LOOKS: Duration = Duration::from_millis(100);

/// It closes with this value.
pub struct Dialog {
    process: OwnedHandle,
    input: PipeWriter,
    answers: Receiver<String>,
}

impl Dialog {
    /// Opens it in the session of a person. It has the rights of this service. So the other programs there can neither click
    /// in it nor read what someone types.
    pub fn open(session: u32, kind: &str) -> io::Result<Self> {
        let ((their_input, input), (output, their_output)) = (io::pipe()?, io::pipe()?);
        let program = std::env::current_exe()?.with_file_name(PROGRAM);
        let line = format!("\"{}\" {kind}", program.display());
        let process = start(&line, session, [their_input.as_raw_handle(), their_output.as_raw_handle()])?;
        drop((their_input, their_output)); // so that its end ends the pipe
        let (sender, answers) = channel();
        thread::spawn(move || {
            let lines = BufReader::new(output).lines().map_while(Result::ok);
            lines.map(|line| sender.send(line)).take_while(Result::is_ok).for_each(drop);
        });
        Ok(Self { process, input, answers })
    }

    pub fn send(&mut self, line: &str) -> io::Result<()> {
        writeln!(self.input, "{line}")
    }

    /// The next answer. It is empty if the dialog has ended without one, and None if the time is over before.
    pub fn answer(&self, end: Option<Instant>, is_over: &dyn Fn() -> bool) -> Option<String> {
        while !is_over() && end.is_none_or(|end| Instant::now() < end) {
            match self.answers.recv_timeout(TIME_BETWEEN_LOOKS) {
                Ok(answer) => return Some(answer),
                Err(RecvTimeoutError::Disconnected) => return Some(String::new()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        None
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        // SAFETY: the process is one of this program, and its handle is open.
        unsafe { TerminateProcess(self.process.as_raw_handle(), 0) };
    }
}

/// Starts a program in a session, with its input and output. It gets no other handle of this one.
fn start(line: &str, session: u32, [input, output]: [HANDLE; 2]) -> io::Result<OwnedHandle> {
    let token = token_for(session)?;
    let (mut line, mut desktop, handles) = (wide(line), wide(r"winsta0\default"), [input, output]);
    let (mut attributes, mut size) = (Vec::<u64>::new(), 0);
    // SAFETY: everything that the structures point to outlives the call. Windows hands over two handles, and each gets an owner.
    unsafe {
        for handle in handles {
            check(SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT))?;
        }
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        attributes.resize(size.div_ceil(size_of::<u64>()), 0);
        let list = attributes.as_mut_ptr().cast::<c_void>();
        check(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
        let (which, length) = (PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, size_of_val(&handles));
        let (value, none) = (handles.as_ptr().cast(), ptr::null_mut());
        check(UpdateProcThreadAttribute(list, 0, which, value, length, none, none.cast()))?;
        let mut start: STARTUPINFOEXW = mem::zeroed();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.lpDesktop = desktop.as_mut_ptr();
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        (start.StartupInfo.hStdInput, start.StartupInfo.hStdOutput) = (input, output);
        start.lpAttributeList = list;
        let mut process: PROCESS_INFORMATION = mem::zeroed();
        let result = check(CreateProcessAsUserW(
            token.as_raw_handle(),
            ptr::null(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            ptr::null(),
            ptr::null(),
            &start.StartupInfo,
            &mut process,
        ));
        DeleteProcThreadAttributeList(list);
        result?;
        drop(OwnedHandle::from_raw_handle(process.hThread));
        Ok(OwnedHandle::from_raw_handle(process.hProcess))
    }
}

/// The rights of this service, for a program in another session. In a terminal, that is the same one.
fn token_for(session: u32) -> io::Result<OwnedHandle> {
    let (mut own, mut token, mut own_session) = (ptr::null_mut(), ptr::null_mut(), 0);
    // SAFETY: Windows hands over two tokens, and each gets an owner. The number has the stated size.
    unsafe {
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own))?;
        let own = OwnedHandle::from_raw_handle(own);
        let (rights, kind) = (TOKEN_ALL_ACCESS, SecurityImpersonation);
        check(DuplicateTokenEx(own.as_raw_handle(), rights, ptr::null(), kind, TokenPrimary, &mut token))?;
        let token = OwnedHandle::from_raw_handle(token);
        check(ProcessIdToSessionId(GetCurrentProcessId(), &mut own_session))?;
        if own_session != session {
            let (value, size) = ((&raw const session).cast(), size_of_val(&session) as u32);
            check(SetTokenInformation(token.as_raw_handle(), TokenSessionId, value, size))?;
        }
        Ok(token)
    }
}

/// The session of whoever is at the screen, or works with this PC from elsewhere.
pub fn at_the_screen() -> Option<u32> {
    let (mut sessions, mut count) = (ptr::null_mut::<WTS_SESSION_INFOW>(), 0);
    // SAFETY: Windows hands over so many entries, and takes them back once.
    unsafe {
        check(WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut sessions, &mut count)).ok()?;
        let all = slice::from_raw_parts(sessions, count as usize).iter();
        let active = all.filter(|session| session.State == WTSActive).map(|session| session.SessionId);
        let session = active.filter_map(with_user).next();
        WTSFreeMemory(sessions.cast());
        session
    }
}

/// None if nobody has signed in there.
pub fn with_user(session: u32) -> Option<u32> {
    let (mut name, mut size) = (ptr::null_mut(), 0);
    // SAFETY: Windows hands over a text that ends with a 0, and takes it back once.
    unsafe {
        let server = WTS_CURRENT_SERVER_HANDLE;
        check(WTSQuerySessionInformationW(server, session, WTSUserName, &mut name, &mut size)).ok()?;
        let has_user = *name != 0;
        WTSFreeMemory(name.cast());
        has_user.then_some(session)
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
