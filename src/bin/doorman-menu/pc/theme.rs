use doorman::Theme;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmSetWindowAttribute,
};
use windows::core::BOOL;

use super::registry;

/// Whether the windows of apps are dark.
pub fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::System => !is_light("AppsUseLightTheme"),
        Theme::Light => false,
        Theme::Dark => true,
    }
}

/// People can choose that apart from the windows.
pub fn is_taskbar_dark() -> bool {
    !is_light("SystemUsesLightTheme")
}

fn is_light(setting: &str) -> bool {
    registry::number(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", setting) != Some(0)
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
