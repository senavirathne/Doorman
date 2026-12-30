use std::ffi::c_void;

use doorman::Theme;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmSetWindowAttribute,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{BOOL, PCWSTR, w};

/// Whether the windows of apps are dark.
pub fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::System => !is_light(w!("AppsUseLightTheme")),
        Theme::Light => false,
        Theme::Dark => true,
    }
}

/// People can choose that apart from the windows.
pub fn is_taskbar_dark() -> bool {
    !is_light(w!("SystemUsesLightTheme"))
}

fn is_light(setting: PCWSTR) -> bool {
    let place = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let (mut value, mut size) = (1u32, size_of::<u32>() as u32);
    // SAFETY: the number has the stated size.
    let result = unsafe {
        let number = Some((&raw mut value).cast::<c_void>());
        RegGetValueW(HKEY_CURRENT_USER, place, setting, RRF_RT_REG_DWORD, None, number, Some(&mut size))
    };
    result != ERROR_SUCCESS || value != 0
}

pub fn set_dark(window: HWND, is_dark: bool) {
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL::from(is_dark));
}

/// As Windows' own menus have them.
pub fn round_corners(window: HWND) {
    set(window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
}

fn set<T>(window: HWND, what: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: the value has the stated size, and Windows only reads it.
    let _ = unsafe { DwmSetWindowAttribute(window, what, (&raw const *value).cast(), size_of::<T>() as u32) };
}
