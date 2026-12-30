//! Keeps the dialogs in front of all other windows. Otherwise, Windows shows them behind the one that someone uses, and only
//! lets a button blink in the taskbar.

use std::io;
use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, FindWindowW, GetSystemMetrics, HWND_TOPMOST, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows_sys::w;

/// The owner for a dialog, which nobody sees. It stays until this program ends.
pub fn owner() -> io::Result<HWND> {
    new_window(WS_POPUP)
}

/// The same for what someone has just asked for. It gets the keyboard, if the program that they use has allowed that, and keeps
/// it between two dialogs. For that, it counts as visible, but it has no size.
pub fn owner_with_keyboard() -> io::Result<HWND> {
    let owner = new_window(WS_POPUP | WS_VISIBLE)?;
    take_keyboard(owner);
    Ok(owner)
}

pub fn take_keyboard(owner: HWND) {
    // SAFETY: the window is there.
    unsafe { SetForegroundWindow(owner) };
}

/// Lets the next dialog have it, because someone has just used this one.
pub fn pass_keyboard_on() {
    // SAFETY: this only passes on a right. If the program doesn't have it, then nothing happens.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// In the middle of the screen.
fn new_window(style: u32) -> io::Result<HWND> {
    // SAFETY: Windows has this class itself, and both texts end with a 0.
    let window = unsafe {
        let [x, y] = [SM_CXSCREEN, SM_CYSCREEN].map(|size| GetSystemMetrics(size) / 2);
        let (above, none) = (WS_EX_TOPMOST | WS_EX_TOOLWINDOW, ptr::null_mut());
        CreateWindowExW(above, w!("Static"), w!("Doorman"), style, x, y, 0, 0, none, none, none, ptr::null())
    };
    if window.is_null() { Err(io::Error::last_os_error()) } else { Ok(window) }
}

/// Another program of Windows shows the sign-in dialog, so the owner doesn't lift it. This does, as soon as it is there.
pub fn lift_sign_in() {
    const LOOKS: usize = 200;
    thread::spawn(|| {
        for _ in 0..LOOKS {
            // SAFETY: the text ends with a 0. If the window is gone by then, nothing happens.
            unsafe {
                let dialog = FindWindowW(w!("Credential Dialog Xaml Host"), ptr::null());
                if !dialog.is_null() {
                    SetWindowPos(dialog, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    return;
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}
