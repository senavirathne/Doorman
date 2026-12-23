//! Tells who sends a request. Doorman's own app may change rules without a password.

use std::fs;
use std::mem;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// In the folder that administrators can change without a password, so the owner counts too.
const PROGRAM: &str = "/Applications/Doorman.app/Contents/MacOS/Doorman";

// From <sys/un.h> and <sys/proc_info.h>
const SOL_LOCAL: libc::c_int = 0;
const LOCAL_PEERPID: libc::c_int = 2;
const LOCAL_PEERTOKEN: libc::c_int = 6;
const MAXPATHLEN: usize = 4 * 1024;

unsafe extern "C" {
    fn proc_pidpath_audittoken(token: *const [u32; 8], buffer: *mut libc::c_void, length: u32) -> libc::c_int;
}

/// The kernel's token for the process that has last used the other end of the socket. It changes when the process
/// becomes another program.
pub fn token(client: BorrowedFd) -> Option<[u32; 8]> {
    let mut token = [0u32; 8];
    let mut length = mem::size_of_val(&token) as libc::socklen_t;
    let mut path = vec![0u8; MAXPATHLEN];
    // SAFETY: both buffers have the stated lengths, and outlive the calls.
    let written = unsafe {
        let buffer = token.as_mut_ptr().cast();
        if libc::getsockopt(client.as_raw_fd(), SOL_LOCAL, LOCAL_PEERTOKEN, buffer, &mut length) != 0 {
            return None;
        }
        proc_pidpath_audittoken(&token, path.as_mut_ptr().cast(), MAXPATHLEN as u32)
    };
    path.truncate(usize::try_from(written).ok()?);
    (path == Path::new(PROGRAM).as_os_str().as_bytes() && belongs_to_root()).then_some(token)
}

/// The number of the process that has last used the other end of the socket.
pub fn process(client: BorrowedFd) -> Option<i32> {
    let mut process: libc::pid_t = 0;
    let mut length = size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: the buffer has the stated length, and outlives the call.
    let result = unsafe {
        libc::getsockopt(client.as_raw_fd(), SOL_LOCAL, LOCAL_PEERPID, (&raw mut process).cast(), &mut length)
    };
    (result == 0).then_some(process)
}

/// Whether only root can have put the program there: it and the folders of the app belong to root.
fn belongs_to_root() -> bool {
    Path::new(PROGRAM).ancestors().take(4).all(|path| {
        fs::symlink_metadata(path).is_ok_and(|file| file.uid() == 0 && file.mode() & 0o022 == 0 && !file.is_symlink())
    })
}
