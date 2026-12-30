use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::{env, process};

use doorman::Settings;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{NIN_SELECT, NINF_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DefWindowProcW, FindWindowW, GetSystemMetrics, IDC_ARROW, IsIconic,
    LoadCursorW, LoadIconW, MB_ICONERROR, MB_OK, MINMAXINFO, MessageBoxW, PostMessageW, RegisterClassExW,
    RegisterWindowMessageW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_SETFOCUS, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CLIPCHILDREN,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::events::handle_event;
use super::frame::Frame;
use super::menu::{FORGET, Menu};
use super::news::{Tidings, listen};
use super::taskbar::{State, numbered};
use super::web_view::Browser;

/// What this program tells its own windows. A web view wants something.
pub const REQUESTED: u32 = WM_APP + 1;
/// A page is there.
pub const LOADED: u32 = WM_APP + 2;
/// Someone has clicked the icon.
pub const CLICKED: u32 = WM_APP + 3;
/// The firewall has news, or something else has happened in another thread.
pub const TIDINGS: u32 = WM_APP + 4;
/// Someone has started the program again, because they want to see something.
const OPEN: u32 = WM_APP + 5;

pub const CLASS: PCWSTR = w!("Doorman");
/// How Windows starts it when somebody signs in. Then only the icon appears.
const AT_SIGN_IN: &str = "at-sign-in";
const APP_ICON: u16 = 1;
/// Of what is in the window, on a screen without scaling.
const SIZE: (i32, i32) = (960, 640);
const SMALLEST: (i32, i32) = (560, 320);

thread_local! {
    /// Windows calls a function for each message. This is where that finds everything.
    static APP: OnceCell<Rc<App>> = const { OnceCell::new() };
}

/// The icon, the menu and the window.
pub struct App {
    menu: Menu,
    window: Frame,
    browser: OnceCell<Browser>,
    tidings: Receiver<Tidings>,
    /// What the firewall has said last.
    is_on: Cell<bool>,
    is_complete: Cell<bool>,
    /// Windows sends this message when the taskbar is new.
    new_taskbar: u32,
}

/// Shows the icon, until someone quits.
pub fn run() {
    if let Err(error) = start() {
        let text = HSTRING::from(format!("Doorman can’t show its menu: {}", error.message()));
        // SAFETY: the texts outlive the call.
        unsafe { MessageBoxW(None, &text, w!("Doorman"), MB_OK | MB_ICONERROR) };
        process::exit(1);
    }
    loop {
        handle_event(std::time::Duration::MAX);
    }
}

fn start() -> Result<()> {
    let is_quiet = env::args().nth(1).as_deref() == Some(AT_SIGN_IN);
    // SAFETY: this is the first thing that the program does, in the thread of the windows.
    unsafe {
        let _one = CreateMutexW(None, false, w!(r"Local\Doorman menu"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY); // the other one comes to the front
            let window = FindWindowW(CLASS, super::frame::NAME)?;
            let _ = PostMessageW(Some(window), OPEN, WPARAM(0), LPARAM(0));
            process::exit(0);
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let program = HINSTANCE::from(GetModuleHandleW(None)?);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(on_message),
            hInstance: program,
            hIcon: LoadIconW(Some(program), numbered(APP_ICON))?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
    }
    let app = App::new()?;
    APP.with(|place| drop(place.set(app.clone())));
    app.follow_settings();
    if !is_quiet {
        app.show_window("");
    }
    Ok(())
}

unsafe extern "system" fn on_message(window: HWND, message: u32, what: WPARAM, value: LPARAM) -> LRESULT {
    let app = APP.with(|app| app.get().cloned());
    let answer = app.and_then(|app| app.handle(window, message, what, value));
    // SAFETY: Windows wants to have this for all others.
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(window, message, what, value) })
}

impl App {
    fn new() -> Result<Rc<Self>> {
        let menu = Menu::new()?;
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let window = Frame::new(super::frame::NAME, style, WINDOW_EX_STYLE::default(), SMALLEST)?;
        let (sender, tidings) = mpsc::channel();
        listen(sender, menu.frame.handle);
        // SAFETY: the text ends with a 0.
        let new_taskbar = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let (browser, yes) = (OnceCell::new(), || Cell::new(true));
        Ok(Rc::new(Self { menu, window, browser, tidings, is_on: yes(), is_complete: yes(), new_taskbar }))
    }

    /// It starts when someone wants to see the first page.
    pub fn browser(&self) -> Result<&Browser> {
        if let Some(browser) = self.browser.get() {
            return Ok(browser);
        }
        let browser = Browser::start()?;
        Ok(self.browser.get_or_init(|| browser))
    }

    /// None if Windows should do what it always does.
    fn handle(self: &Rc<Self>, window: HWND, message: u32, what: WPARAM, value: LPARAM) -> Option<LRESULT> {
        let is_menu = window == self.menu.frame.handle;
        let frame = if is_menu { &self.menu.frame } else { &self.window };
        let low = |number: usize| (number & 0xffff) as u32;
        match message {
            REQUESTED => {
                let _ = frame.view().map(|view| view.server().answer_new());
            }
            LOADED if is_menu => self.menu.appear(),
            CLICKED if [NIN_SELECT, NIN_SELECT | NINF_KEY, WM_CONTEXTMENU].contains(&low(value.0 as usize)) => {
                self.tell_problem(self.menu.toggle(self));
            }
            TIDINGS => self.tidings.try_iter().for_each(|tidings| self.hear(tidings)),
            OPEN => self.show_window(""),
            WM_SIZE => {
                let _ = frame.view().map(|view| view.fit(window));
                return None;
            }
            WM_SETFOCUS => {
                let _ = frame.view().map(|view| view.focus());
            }
            WM_ACTIVATE if is_menu && low(what.0) == WA_INACTIVE => self.menu.lose_focus(),
            WM_DPICHANGED => {
                // SAFETY: with this message, Windows says where the window should be now.
                frame.move_to(unsafe { *(value.0 as *const RECT) });
            }
            WM_GETMINMAXINFO => {
                // SAFETY: with this message, Windows hands over the limits, which belong to this thread.
                frame.limit(unsafe { &mut *(value.0 as *mut MINMAXINFO) });
            }
            WM_ERASEBKGND => {
                frame.paint(what);
                return Some(LRESULT(1));
            }
            WM_SETTINGCHANGE if is_menu => self.follow_settings(), // such as Windows' own theme
            WM_TIMER if is_menu && what.0 == FORGET => self.menu.forget(),
            WM_CLOSE if is_menu => self.tell_problem(self.menu.pin(false, self)),
            WM_CLOSE => self.close_window(),
            message if is_menu && message == self.new_taskbar => self.menu.icon.add(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Something has happened in another thread.
    fn hear(self: &Rc<Self>, tidings: Tidings) {
        match tidings {
            Tidings::Switched(is_on) => {
                self.is_on.set(is_on);
                self.show_state();
            }
            Tidings::IsComplete(is_complete) => {
                self.is_complete.set(is_complete);
                self.show_state();
            }
            Tidings::Clicked(page) => self.show_window(&page),
            Tidings::Settings => self.follow_settings(),
        }
    }

    fn show_state(&self) {
        self.menu.icon.show(match (self.is_on.get(), self.is_complete.get()) {
            (false, _) => State::Off,
            (true, false) => State::Limited,
            (true, true) => State::On,
        });
    }

    /// Someone has changed something, such as with `doorman set pin on`.
    fn follow_settings(self: &Rc<Self>) {
        let Settings { is_pinned, theme, .. } = Settings::load(&doorman::user_folder());
        self.menu.frame.set_theme(theme);
        self.window.set_theme(theme);
        self.menu.icon.refresh();
        if is_pinned != self.menu.is_pinned() {
            self.tell_problem(self.menu.pin(is_pinned, self));
        }
    }

    /// Opens the window with a page, or brings it to the front. An empty address is the profile in use, and only that stays as
    /// it is if the window is open.
    pub fn show_window(self: &Rc<Self>, address: &str) {
        let frame = &self.window;
        if !self.menu.is_pinned() {
            self.menu.close();
        }
        let is_open = frame.is_visible();
        if !is_open || !address.is_empty() {
            self.tell_problem(frame.load(address, self));
        }
        if !is_open {
            frame.move_to(self.middle());
        }
        // SAFETY: the window is there.
        unsafe {
            let how = if IsIconic(frame.handle).as_bool() { SW_RESTORE } else { SW_SHOW };
            let _ = ShowWindow(frame.handle, how);
            let _ = SetForegroundWindow(frame.handle);
        }
        let _ = frame.view().map(|view| view.set_visible(true).and_then(|()| view.focus()));
    }

    /// Of the main screen.
    fn middle(&self) -> RECT {
        let (width, height) = (self.window.scaled(SIZE.0), self.window.scaled(SIZE.1));
        // SAFETY: this only returns numbers.
        let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let (left, top) = ((screen.0 - width) / 2, (screen.1 - height) / 2);
        self.window.around(RECT { left, top, right: left + width, bottom: top + height })
    }

    /// Its pages need no memory until someone opens it again.
    fn close_window(&self) {
        // SAFETY: the window is there.
        let _ = unsafe { ShowWindow(self.window.handle, SW_HIDE) };
        self.window.forget_view();
    }

    pub fn close_menu(&self) {
        if !self.menu.is_pinned() {
            self.menu.close();
        }
    }

    pub fn toggle_pin(self: &Rc<Self>) {
        self.tell_problem(self.menu.pin(!self.menu.is_pinned(), self));
    }

    /// While somebody has to approve something, and afterwards.
    pub fn keep_menu(&self, stays: bool) {
        self.menu.stay(stays);
    }

    pub fn is_icon_hidden(&self) -> bool {
        self.menu.icon.is_hidden()
    }

    /// Ends the program.
    pub fn quit(&self) -> ! {
        self.menu.icon.remove();
        process::exit(0)
    }

    fn tell_problem(&self, result: Result<()>) {
        let Err(error) = result else { return };
        let text = HSTRING::from(format!("Doorman can’t show its pages: {}", error.message()));
        // SAFETY: the texts outlive the call.
        unsafe { MessageBoxW(None, &text, w!("Doorman"), MB_OK | MB_ICONERROR) };
    }
}
