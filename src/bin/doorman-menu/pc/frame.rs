use std::cell::{Cell, RefCell};
use std::rc::Rc;

use doorman::Theme;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HDC, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, IsWindowVisible, MINMAXINFO,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{PCWSTR, Result, w};

use super::app::{App, CLASS};
use super::theme;
use super::web_view::WebView;

/// A window with a web view that fills it.
pub struct Frame {
    pub handle: HWND,
    view: RefCell<Option<Rc<WebView>>>,
    theme: Cell<Theme>,
    /// The smallest size of what is in it, on a screen without scaling.
    smallest: (i32, i32),
}

impl Frame {
    /// Nobody sees it yet.
    pub fn new(title: PCWSTR, style: WINDOW_STYLE, more: WINDOW_EX_STYLE, smallest: (i32, i32)) -> Result<Self> {
        // SAFETY: the class is there for as long as the program runs.
        let handle = unsafe {
            let program = Some(HINSTANCE::from(GetModuleHandleW(None)?));
            CreateWindowExW(more, CLASS, title, style, 0, 0, 0, 0, None, None, program, None)?
        };
        Ok(Self { handle, view: RefCell::default(), theme: Cell::new(Theme::System), smallest })
    }

    pub fn is_visible(&self) -> bool {
        // SAFETY: this only returns whether it is.
        unsafe { IsWindowVisible(self.handle) }.as_bool()
    }

    /// Loads a page. The window gets a message once it is there.
    pub fn load(&self, address: &str, app: &Rc<App>) -> Result<()> {
        let present = self.view.borrow().clone();
        let view = match present {
            Some(view) => view,
            None => {
                let view = Rc::new(WebView::new(app.browser()?, self.handle, app)?);
                view.set_dark(theme::is_dark(self.theme.get()))?;
                self.view.replace(Some(view.clone()));
                view
            }
        };
        view.load(address)
    }

    pub fn view(&self) -> Option<Rc<WebView>> {
        self.view.borrow().clone()
    }

    /// Its pages need no memory while nobody looks at them for a long time.
    pub fn forget_view(&self) {
        self.view.take();
    }

    pub fn set_theme(&self, theme: Theme) {
        self.theme.set(theme);
        let is_dark = theme::is_dark(theme);
        theme::set_dark(self.handle, is_dark);
        let _ = self.view().map(|view| view.set_dark(is_dark));
    }

    /// So many pixels are this much on a screen without scaling.
    pub fn scaled(&self, length: i32) -> i32 {
        // SAFETY: the window is there.
        length * unsafe { GetDpiForWindow(self.handle) }.max(96) as i32 / 96
    }

    /// The place of the whole window for what is in it.
    pub fn around(&self, mut content: RECT) -> RECT {
        // SAFETY: the window is there, and Windows changes the rectangle.
        unsafe {
            let [style, more] = [GWL_STYLE, GWL_EXSTYLE].map(|what| GetWindowLongPtrW(self.handle, what) as u32);
            let scale = GetDpiForWindow(self.handle);
            let _ = AdjustWindowRectExForDpi(&mut content, WINDOW_STYLE(style), false, WINDOW_EX_STYLE(more), scale);
        }
        content
    }

    /// Where the window can be with content of this size, on a screen without scaling: around a point, and as large as that
    /// screen has room for. It never covers the taskbar.
    pub fn place(&self, size: (i32, i32), around: POINT, margin: i32) -> RECT {
        let content = RECT { left: 0, top: 0, right: self.scaled(size.0), bottom: self.scaled(size.1) };
        let (window, room, margin) = (self.around(content), room(around), self.scaled(margin));
        let along = |middle: i32, length: i32, first: i32, last: i32| {
            let length = length.min(last - first - 2 * margin);
            let start = middle.saturating_sub(length / 2).min(last - margin - length).max(first + margin);
            (start, start + length)
        };
        let (left, right) = along(around.x, window.right - window.left, room.left, room.right);
        let (top, bottom) = along(around.y, window.bottom - window.top, room.top, room.bottom);
        RECT { left, top, right, bottom }
    }

    pub fn move_to(&self, RECT { left, top, right, bottom }: RECT) {
        let how = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: the window is there.
        let _ = unsafe { SetWindowPos(self.handle, None, left, top, right - left, bottom - top, how) };
    }

    /// Windows asks for this while someone changes the size.
    pub fn limit(&self, limits: &mut MINMAXINFO) {
        let (right, bottom) = (self.scaled(self.smallest.0), self.scaled(self.smallest.1));
        let RECT { left, top, right, bottom } = self.around(RECT { left: 0, top: 0, right, bottom });
        limits.ptMinTrackSize = POINT { x: right - left, y: bottom - top };
    }

    /// Until the web view has drawn something, the window has the color of the pages.
    pub fn paint(&self, on: WPARAM) {
        let color = if theme::is_dark(self.theme.get()) { 0x20_1e1e } else { 0xff_ffff };
        let mut place = RECT::default();
        // SAFETY: Windows hands over what to paint on. The brush goes back once.
        unsafe {
            let _ = GetClientRect(self.handle, &mut place);
            let brush = CreateSolidBrush(COLORREF(color));
            FillRect(HDC(on.0 as *mut _), &place, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

pub const NAME: PCWSTR = w!("Doorman");

/// What the taskbar leaves free of the screen with this place, or of the main one if no screen has it.
pub fn room(place: POINT) -> RECT {
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: Windows fills the structure, which has the stated size.
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(place, MONITOR_DEFAULTTOPRIMARY), &mut screen) };
    screen.rcWork
}

pub fn middle(RECT { left, top, right, bottom }: RECT) -> POINT {
    POINT { x: i32::midpoint(left, right), y: i32::midpoint(top, bottom) }
}
