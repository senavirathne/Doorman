use std::cell::Cell;
use std::rc::Rc;

use doorman::{Setting, Settings, user_folder};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, HWND_TOPMOST, KillTimer, SW_HIDE, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_STYLE,
    WS_CAPTION, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{Result, w};

use super::app::App;
use super::frame::Frame;
use super::taskbar::Icon;
use super::theme;

/// Wide enough for a name, a switch and the options of a connection.
const SIZE: (i32, i32) = (380, 500);
/// To the taskbar and to the edge of the screen, as with Windows' own menus.
const MARGIN: i32 = 12;
const BELOW_ICON: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CLIPCHILDREN.0);
const PINNED: WINDOW_STYLE = WINDOW_STYLE(BELOW_ICON.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0);
/// So long, a closed menu opens at once again.
const MILLISECONDS_TO_FORGET: u32 = 5 * 60 * 1000;
pub const FORGET: usize = 1;

/// The menu that opens at the icon.
pub struct Menu {
    pub frame: Frame,
    pub icon: Icon,
    /// It stays open, in a window that people can move.
    is_pinned: Cell<bool>,
    /// It opens as soon as its page is there.
    opens: Cell<bool>,
    /// Somebody has to approve something, and clicks elsewhere for that.
    stays: Cell<bool>,
    /// A click on the icon closes it, because the menu is no longer in front then. The same click must not open it again.
    has_just_closed: Cell<bool>,
}

impl Menu {
    pub fn new() -> Result<Self> {
        let frame = Frame::new(w!("Doorman live"), BELOW_ICON, WS_EX_TOOLWINDOW | WS_EX_TOPMOST, (340, 160))?;
        theme::round_corners(frame.handle);
        let icon = Icon::new(frame.handle);
        let no = Cell::default;
        Ok(Self { frame, icon, is_pinned: no(), opens: no(), stays: no(), has_just_closed: no() })
    }

    /// Someone has clicked the icon.
    pub fn toggle(&self, app: &Rc<App>) -> Result<()> {
        if self.has_just_closed.take() {
            return Ok(());
        }
        if self.is_pinned.get() {
            return self.pin(false, app);
        }
        if self.frame.is_visible() {
            self.close();
            return Ok(());
        }
        self.open(app)
    }

    fn open(&self, app: &Rc<App>) -> Result<()> {
        self.opens.set(true);
        self.frame.load("?menu", app)
    }

    /// Its page is there.
    pub fn appear(&self) {
        if !self.opens.take() {
            return;
        }
        self.frame.move_to(self.place());
        let view = self.frame.view();
        // SAFETY: the window is there.
        unsafe {
            let _ = KillTimer(Some(self.frame.handle), FORGET);
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.frame.handle, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
            let _ = SetForegroundWindow(self.frame.handle);
        }
        let _ = view.map(|view| view.set_visible(true).and_then(|()| view.focus()));
    }

    /// Next to the icon, or in the corner where the clock is. It never covers the taskbar.
    fn place(&self) -> RECT {
        let (width, height) = (self.frame.scaled(SIZE.0), self.frame.scaled(SIZE.1));
        let icon = self.icon.place();
        let at = icon.map_or(POINT { x: i32::MAX, y: i32::MAX }, |icon| POINT {
            x: i32::midpoint(icon.left, icon.right),
            y: i32::midpoint(icon.top, icon.bottom),
        });
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: Windows fills the structure, which has the stated size.
        let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY), &mut screen) };
        let (room, margin) = (screen.rcWork, self.frame.scaled(MARGIN));
        let within = |wanted: i32, first: i32, last: i32| wanted.min(last).max(first);
        let left = within(at.x.saturating_sub(width / 2), room.left + margin, room.right - margin - width);
        let top = within(at.y.saturating_sub(height / 2), room.top + margin, room.bottom - margin - height);
        self.frame.around(RECT { left, top, right: left + width, bottom: top + height })
    }

    pub fn close(&self) {
        // SAFETY: the window is there.
        unsafe {
            let _ = ShowWindow(self.frame.handle, SW_HIDE);
            SetTimer(Some(self.frame.handle), FORGET, MILLISECONDS_TO_FORGET, None);
        }
        let _ = self.frame.view().map(|view| view.set_visible(false));
    }

    /// The timer is over.
    pub fn forget(&self) {
        // SAFETY: the window is there.
        let _ = unsafe { KillTimer(Some(self.frame.handle), FORGET) };
        if !self.frame.is_visible() {
            self.frame.forget_view();
        }
    }

    /// Another window is in front now.
    pub fn lose_focus(&self) {
        if self.frame.is_visible() && !self.is_pinned.get() && !self.stays.get() {
            self.has_just_closed.set(self.icon.is_pressed());
            self.close();
        }
    }

    /// While somebody has to approve something, and afterwards.
    pub fn stay(&self, stays: bool) {
        self.stays.set(stays);
        if !stays && self.frame.is_visible() {
            // SAFETY: the window is there. Windows' question was in front.
            let _ = unsafe { SetForegroundWindow(self.frame.handle) };
        }
    }

    pub fn is_pinned(&self) -> bool {
        self.is_pinned.get()
    }

    /// Gives the menu a frame, with everything that is open in it, or takes that away and closes it.
    pub fn pin(&self, is_wanted: bool, app: &Rc<App>) -> Result<()> {
        let is_open = self.frame.is_visible();
        let content = self.content();
        if !is_wanted {
            self.close();
        }
        self.is_pinned.set(is_wanted);
        save_pin(is_wanted);
        let style = if is_wanted { PINNED } else { BELOW_ICON };
        // SAFETY: the window is there.
        unsafe {
            SetWindowLongPtrW(self.frame.handle, GWL_STYLE, style.0 as isize);
            if is_wanted && is_open {
                let _ = ShowWindow(self.frame.handle, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            }
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
            let _ = SetWindowPos(self.frame.handle, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
        }
        if is_wanted && is_open {
            self.frame.move_to(self.frame.around(content)); // so that what people see stays where it is
        }
        if is_wanted && !is_open { self.open(app) } else { Ok(()) }
    }

    /// Where the page is on the screen.
    fn content(&self) -> RECT {
        let (mut size, mut corner) = (RECT::default(), POINT::default());
        // SAFETY: the window is there, and Windows fills both.
        unsafe {
            let _ = GetClientRect(self.frame.handle, &mut size);
            let _ = ClientToScreen(self.frame.handle, &mut corner);
        }
        RECT { left: corner.x, top: corner.y, right: corner.x + size.right, bottom: corner.y + size.bottom }
    }
}

fn save_pin(is_pinned: bool) {
    let mut settings = Settings::load(&user_folder());
    settings.set(Setting::Pin(is_pinned));
    let _ = settings.save(&user_folder()); // then only the command doesn't know it
}
