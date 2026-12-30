//! Who runs a program, and what they may do.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::abort;
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, RevertToSelf, SID_AND_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenGroups, TokenUser,
    WinBuiltinAdministratorsSid,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};

use super::text;

/// What Windows gives each program when it starts: the user, their groups and their rights.
pub struct Token(OwnedHandle);

impl From<OwnedHandle> for Token {
    fn from(token: OwnedHandle) -> Self {
        Self(token)
    }
}

impl Token {
    /// The one of this program.
    pub fn own() -> io::Result<Self> {
        // SAFETY: Windows hands over a token.
        Self::handed_over(|token| unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, token) })
    }

    /// The one of the program at the other end of a pipe. Windows only tells it after that one has sent something.
    pub fn of_client(pipe: &impl AsRawHandle) -> io::Result<Self> {
        const AS_THIS_PROGRAM: i32 = 1;
        // SAFETY: the pipe is open. This thread has the rights of the other program only until the end of the block.
        unsafe {
            check(ImpersonateNamedPipeClient(pipe.as_raw_handle()))?;
            let token =
                Self::handed_over(|token| OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, AS_THIS_PROGRAM, token));
            if RevertToSelf() == 0 {
                abort(); // nothing may go on with somebody else's rights
            }
            token
        }
    }

    fn handed_over(open: impl FnOnce(&mut HANDLE) -> i32) -> io::Result<Self> {
        let mut token = ptr::null_mut();
        check(open(&mut token))?;
        // SAFETY: Windows has handed it over, and it has no other owner.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(token) }))
    }

    /// Such as `S-1-5-18` for a service of Windows itself.
    pub fn user(&self) -> io::Result<String> {
        let user = self.ask(TokenUser)?;
        // SAFETY: Windows has filled the structure, and its identifier points into the same buffer. The text goes back once.
        unsafe {
            let mut name = ptr::null_mut();
            check(ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut name))?;
            let user = text(name);
            LocalFree(name.cast());
            Ok(user)
        }
    }

    /// Whether the program may do everything, because someone has started it as an administrator.
    pub fn is_elevated(&self) -> io::Result<bool> {
        let elevation = self.ask(TokenElevation)?;
        // SAFETY: Windows has filled the structure.
        Ok(unsafe { (*elevation.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated } != 0)
    }

    /// Whether the user is an administrator. Windows starts most of their programs without the rights of one, but the group is
    /// there even then.
    pub fn is_of_administrator(&self) -> io::Result<bool> {
        let groups = self.ask(TokenGroups)?;
        // SAFETY: Windows has filled the structure with so many groups, and their identifiers point into the same buffer.
        unsafe {
            let groups = groups.as_ptr().cast::<TOKEN_GROUPS>();
            let first = (&raw const (*groups).Groups).cast();
            let groups: &[SID_AND_ATTRIBUTES] = slice::from_raw_parts(first, (*groups).GroupCount as usize);
            Ok(groups.iter().any(|group| IsWellKnownSid(group.Sid, WinBuiltinAdministratorsSid) != 0))
        }
    }

    /// In a buffer whose start is right for every structure.
    fn ask(&self, about: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
        let (token, mut length) = (self.0.as_raw_handle(), 0);
        // SAFETY: the buffer has the stated size. Without one, Windows says how long it has to be.
        unsafe {
            GetTokenInformation(token, about, ptr::null_mut(), 0, &mut length);
            let mut answer = vec![0u64; (length as usize).div_ceil(size_of::<u64>()).max(1)];
            check(GetTokenInformation(token, about, answer.as_mut_ptr().cast(), length, &mut length))?;
            Ok(answer)
        }
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
