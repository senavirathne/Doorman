//! Ends the work of a program from anywhere in it, or from another one that knows the name.

use std::io;
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};

use super::wide;

/// Once it is set, it stays so.
pub struct Stop(HANDLE);

// SAFETY: Windows allows the use of an event from any thread.
unsafe impl Send for Stop {}
unsafe impl Sync for Stop {}

impl Stop {
    /// Only this program can set it.
    pub fn new() -> io::Result<Self> {
        Self::named(ptr::null())
    }

    /// Administrators can set it from another program.
    pub fn with_name(name: &str) -> io::Result<Self> {
        Self::named(wide(name).as_ptr())
    }

    fn named(name: *const u16) -> io::Result<Self> {
        // SAFETY: there is no name, or it ends with a 0.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, name) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(event)) }
    }

    /// The one that another program has made.
    pub fn of_another(name: &str) -> io::Result<Self> {
        // SAFETY: the name ends with a 0.
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(event)) }
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }

    pub fn set(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.0) };
    }

    /// Waits until it is set, or for so long.
    pub fn wait(&self, time: Option<Duration>) {
        let time = time.map_or(INFINITE, |time| time.as_millis() as u32);
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(self.0, time) };
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        // SAFETY: the event is open, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}
