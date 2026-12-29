//! The user that runs this program.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::text;

/// Such as `S-1-5-18` for a service of Windows itself.
pub fn own_user() -> io::Result<String> {
    let (mut token, mut length) = (ptr::null_mut(), 0);
    let mut user = [0u64; 32]; // more than the structure and the longest identifier need
    // SAFETY: the buffer has the stated size, and the identifier points into it. The handle and the text go back once.
    unsafe {
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token))?;
        let size = size_of_val(&user) as u32;
        let result = check(GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(), size, &mut length));
        CloseHandle(token);
        result?;
        let mut name = ptr::null_mut();
        check(ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut name))?;
        let own_user = text(name);
        LocalFree(name.cast());
        Ok(own_user)
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
