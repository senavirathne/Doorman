use std::cell::Cell;
use std::env;

use windows::Win32::Foundation::{HINSTANCE, HWND, POINT, RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFY_ICON_MESSAGE,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, HICON};
use windows::core::PCWSTR;

use super::app::CLICKED;
use super::registry;
use super::theme::is_taskbar_dark;

/// What the icon shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    On,
    /// Something keeps Doorman from some of its work.
    Limited,
    Off,
}

/// Doorman's door beside the clock.
pub struct Icon {
    window: HWND,
    state: Cell<State>,
}

impl Icon {
    /// The window gets a message about each click on it.
    pub fn new(window: HWND) -> Self {
        let icon = Self { window, state: Cell::new(State::On) };
        icon.add();
        icon
    }

    /// Also when the taskbar has started again, such as after a crash of Explorer.
    pub fn add(&self) {
        self.tell(NIM_ADD);
        self.tell(NIM_SETVERSION);
    }

    pub fn show(&self, state: State) {
        self.state.set(state);
        self.refresh();
    }

    /// After the taskbar has got another color or size.
    pub fn refresh(&self) {
        self.tell(NIM_MODIFY);
    }

    pub fn remove(&self) {
        self.tell(NIM_DELETE);
    }

    fn tell(&self, message: NOTIFY_ICON_MESSAGE) {
        let (name, picture) = match self.state.get() {
            State::On => ("Doorman", 10),
            State::Limited => ("Doorman can do less right now", 12),
            State::Off => ("Doorman is off", 14),
        };
        let mut about = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: CLICKED,
            hIcon: picture_in_program(picture + u16::from(!is_taskbar_dark())),
            ..Default::default()
        };
        about.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        name.encode_utf16().zip(&mut about.szTip).for_each(|(letter, place)| *place = letter);
        // SAFETY: Windows only reads this.
        let _ = unsafe { Shell_NotifyIconW(message, &about) };
    }

    /// Whether it is only in the small menu beside the visible ones, where Windows 11 puts each new icon. Before Windows 11,
    /// nobody can say.
    pub fn is_hidden(&self) -> bool {
        let Ok(program) = env::current_exe() else { return false };
        // The first part of the path can be a number instead, which stands for a folder.
        let end = format!(r"\{}", program.file_name().unwrap_or_default().display()).to_lowercase();
        let is_own = |place: &String| {
            registry::text(place, "ExecutablePath").is_some_and(|path| path.to_lowercase().ends_with(&end))
        };
        let place = registry::places(r"Control Panel\NotifyIconSettings").into_iter().find(is_own);
        place.is_some_and(|place| registry::number(&place, "IsPromoted") != Some(1))
    }

    /// None while nobody sees it.
    pub fn place(&self) -> Option<RECT> {
        let about = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.window,
            ..Default::default()
        };
        // SAFETY: Windows only reads this.
        unsafe { Shell_NotifyIconGetRect(&about) }.ok()
    }

    /// Whether someone presses the mouse on it right now.
    pub fn is_pressed(&self) -> bool {
        let mut pointer = POINT::default();
        // SAFETY: Windows fills the place.
        let is_down = unsafe { GetCursorPos(&mut pointer).is_ok() && GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 };
        let POINT { x, y } = pointer;
        is_down
            && self
                .place()
                .is_some_and(|place| (place.left..place.right).contains(&x) && (place.top..place.bottom).contains(&y))
    }
}

/// Windows takes the size that is right for the screen.
fn picture_in_program(number: u16) -> HICON {
    // SAFETY: the pictures are a part of this program, for as long as it runs.
    unsafe {
        let program = GetModuleHandleW(None).map(HINSTANCE::from).ok();
        LoadIconMetric(program, numbered(number), LIM_SMALL).unwrap_or_default()
    }
}

/// The name of a picture that has only a number. They are in `App/Windows/doorman.rc`.
pub fn numbered(number: u16) -> PCWSTR {
    PCWSTR(number as *const u16)
}
