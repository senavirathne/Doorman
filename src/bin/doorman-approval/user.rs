//! The user whose session this is.

use std::ffi::{CStr, c_int};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::{env, io};

/// Starts this program again as the user, if it is root, and gives up root for good. macOS shows no windows for a program
/// that was another user before, so that has to be a new one.
pub fn become_user(user: u32) -> io::Result<()> {
    // SAFETY: nothing else runs yet. The entry stays as it is until the next call of getpwuid.
    let home = unsafe {
        if libc::geteuid() == user {
            return Ok(());
        }
        let entry = libc::getpwuid(user).as_ref().ok_or(io::ErrorKind::NotFound)?;
        let home = CStr::from_ptr(entry.pw_dir).to_string_lossy().into_owned();
        check(libc::initgroups(entry.pw_name, entry.pw_gid.cast_signed()))?;
        check(libc::setgid(entry.pw_gid))?;
        check(libc::setuid(user))?;
        if libc::setuid(0) == 0 {
            return Err(io::ErrorKind::PermissionDenied.into()); // it has to be impossible to go back
        }
        home
    };
    Err(Command::new(env::current_exe()?).args(env::args_os().skip(1)).env("HOME", home).exec())
}

/// Also through another group that is part of the administrators.
pub fn is_administrator(user: u32) -> io::Result<bool> {
    const ADMINISTRATORS: libc::gid_t = 80;
    unsafe extern "C" {
        fn mbr_uid_to_uuid(user: libc::uid_t, uuid: *mut [u8; 16]) -> c_int;
        fn mbr_gid_to_uuid(group: libc::gid_t, uuid: *mut [u8; 16]) -> c_int;
        fn mbr_check_membership(user: *const [u8; 16], group: *const [u8; 16], is_member: *mut c_int) -> c_int;
    }
    let error = |number: c_int| if number == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(number)) };
    let (mut user_id, mut group_id, mut is_member) = ([0; 16], [0; 16], 0);
    // SAFETY: the buffers have the size of a UUID, and outlive the calls.
    unsafe {
        error(mbr_uid_to_uuid(user, &mut user_id))?;
        error(mbr_gid_to_uuid(ADMINISTRATORS, &mut group_id))?;
        error(mbr_check_membership(&user_id, &group_id, &mut is_member))?;
    }
    Ok(is_member != 0)
}

fn check(result: c_int) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
