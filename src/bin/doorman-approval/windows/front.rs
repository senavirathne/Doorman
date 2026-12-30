//! Keeps the dialogs in front of all other windows. Otherwise, Windows shows them behind the one that someone uses, and only
//! lets a button blink in the taskbar.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, SetForegroundWindow, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows_sys::w;

/// The owner for a dialog. Nobody sees it, and it stays until this program ends.
pub fn owner() -> io::Result<HWND> {
    // SAFETY: Windows has this class itself, and both texts end with a 0.
    let owner = unsafe {
        let [x, y] = [SM_CXSCREEN, SM_CYSCREEN].map(|size| GetSystemMetrics(size) / 2);
        let (style, none) = (WS_EX_TOPMOST | WS_EX_TOOLWINDOW, ptr::null_mut());
        CreateWindowExW(style, w!("Static"), w!("Doorman"), WS_POPUP, x, y, 0, 0, none, none, none, ptr::null())
    };
    if owner.is_null() { Err(io::Error::last_os_error()) } else { Ok(owner) }
}

/// The same for what someone has just asked for. It also gets the keyboard, if the program that they use has allowed that.
pub fn owner_with_keyboard() -> io::Result<HWND> {
    let owner = owner()?;
    // SAFETY: the window is there.
    unsafe { SetForegroundWindow(owner) };
    Ok(owner)
}
