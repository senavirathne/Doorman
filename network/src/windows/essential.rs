//! What Doorman can't do without.

use std::thread;

use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// For a part that everything depends on. If that fails while it has this, the program ends at once, as if somebody had killed
/// it. Then Windows takes away the adapter with its routes and all filters, and apps connect as if Doorman weren't there.
/// Otherwise the other parts would go on, and nobody would get anywhere.
pub struct Essential;

impl Drop for Essential {
    fn drop(&mut self) {
        if thread::panicking() {
            // SAFETY: this only ends the own process. The usual end would wait for others.
            unsafe { TerminateProcess(GetCurrentProcess(), 1) };
        }
    }
}
