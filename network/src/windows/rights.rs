//! Who may do what.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::PSECURITY_DESCRIPTOR;

use super::wide;

/// Rights in the way that Windows has them.
pub struct Rights {
    descriptor: PSECURITY_DESCRIPTOR,
    size: u32,
}

impl Rights {
    /// From Microsoft's language for them (SDDL), such as `D:P(A;;FA;;;BA)`: administrators may do everything with a file, and
    /// nobody else anything.
    pub fn of(text: &str) -> io::Result<Self> {
        let mut rights = Self { descriptor: ptr::null_mut(), size: 0 };
        let (text, version) = (wide(text), SDDL_REVISION_1);
        // SAFETY: the text ends with a 0, and Windows hands over the rights.
        let result = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                version,
                &mut rights.descriptor,
                &mut rights.size,
            )
        };
        if result == 0 { Err(io::Error::last_os_error()) } else { Ok(rights) }
    }

    /// It is there as long as this value.
    pub fn descriptor(&self) -> PSECURITY_DESCRIPTOR {
        self.descriptor
    }

    pub(crate) fn size(&self) -> u32 {
        self.size
    }
}

impl Drop for Rights {
    fn drop(&mut self) {
        // SAFETY: Windows has handed over this memory, and takes it back once.
        unsafe { LocalFree(self.descriptor) };
    }
}
