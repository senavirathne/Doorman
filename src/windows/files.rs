//! Doorman's folders, where only administrators can change anything.

use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::{fs, iter, ptr};

use doorman_network::windows::Rights;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, IsWellKnownSid, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, SECURITY_ATTRIBUTES, WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, GetDiskFreeSpaceExW};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_READ, REG_CREATED_NEW_KEY, REG_OPTION_VOLATILE, RegCloseKey, RegCreateKeyExW,
};
use windows_sys::w;

/// Windows itself (SY) and administrators (BA) may do everything, also with all that is in the folder later (OICI). It takes
/// over nothing from the folder around it (P).
const FOR_ADMINISTRATORS: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// And everyone may read (FR and FX).
const FOR_EVERYONE_TO_READ: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";

/// For what everyone may know, such as the rules.
pub fn make_folder(folder: &Path) -> io::Result<()> {
    make(folder, FOR_EVERYONE_TO_READ)
}

/// For what the apps do. Only administrators may see that.
pub fn make_private_folder(folder: &Path) -> io::Result<()> {
    make(folder, FOR_ADMINISTRATORS)
}

/// If the folder is there already, it gets these rights again. Every user can make a new one next to those of other programs.
/// So one that doesn't belong to administrators isn't Doorman's.
fn make(folder: &Path, rights: &str) -> io::Result<()> {
    let (name, rights) = (wide(folder.as_os_str()), Rights::of(rights)?);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.descriptor(),
        bInheritHandle: 0,
    };
    // SAFETY: the name ends with a 0, and the rights are there until the end of this function.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() != ErrorKind::AlreadyExists {
        return Err(io::Error::new(error.kind(), format!("{}: {error}", folder.display())));
    }
    if !fs::symlink_metadata(folder)?.is_dir() || !belongs_to_administrators(&name)? {
        let problem = format!("{} is not from Doorman. Delete it, and try again.", folder.display());
        return Err(io::Error::other(problem));
    }
    let (mut list, mut is_there, mut is_default) = (ptr::null_mut(), 0, 0);
    // SAFETY: the list is a part of the rights. Windows only reads it.
    unsafe {
        check(GetSecurityDescriptorDacl(rights.descriptor(), &mut is_there, &mut list, &mut is_default))?;
        let what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        let (nobody, no_list) = (ptr::null_mut(), ptr::null_mut());
        check_number(SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, what, nobody, nobody, list, no_list))
    }
}

fn belongs_to_administrators(name: &[u16]) -> io::Result<bool> {
    let (mut owner, mut rights, none) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: the name ends with a 0. The owner is a part of the rights, which Windows takes back once.
    unsafe {
        check_number(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            none,
            none.cast(),
            none.cast(),
            &mut rights,
        ))?;
        let kinds = [WinBuiltinAdministratorsSid, WinLocalSystemSid];
        let belongs = kinds.into_iter().any(|kind| IsWellKnownSid(owner, kind) != 0);
        LocalFree(rights);
        Ok(belongs)
    }
}

/// The bytes that are left on the disk with this folder.
pub fn free_space(folder: &Path) -> io::Result<u64> {
    let (name, mut free) = (wide(folder.as_os_str()), 0);
    // SAFETY: the name ends with a 0, and Windows fills the number.
    check(unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()) })?;
    Ok(free)
}

/// Whether Windows has started since the last time that somebody asked. It forgets a key of this kind then.
pub fn has_restarted() -> io::Result<bool> {
    let (mut key, mut result) = (ptr::null_mut(), 0);
    // SAFETY: the name ends with a 0, and the key is closed once.
    unsafe {
        check_number(RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Doorman\Started"),
            0,
            ptr::null(),
            REG_OPTION_VOLATILE,
            KEY_READ,
            ptr::null(),
            &mut key,
            &mut result,
        ))?;
        RegCloseKey(key);
    }
    Ok(result == REG_CREATED_NEW_KEY)
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(iter::once(0)).collect()
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// For the functions that return an error's number.
fn check_number(number: u32) -> io::Result<()> {
    if number == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(number as i32)) }
}
