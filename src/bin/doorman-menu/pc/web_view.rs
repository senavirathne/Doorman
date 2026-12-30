//! A web view with Doorman's pages. They come from this program. Nothing in it gets to the internet.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use doorman::{PageAnswer, Pages, Profiles, Wanted, cache_control, rules_path, user_folder};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    ContextMenuRequestedEventHandler, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler, WebResourceRequestedEventHandler,
    take_pwstr,
};
use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, PostMessageW};
use windows::core::{BOOL, Error, HSTRING, Interface, PWSTR, Result, w};

use super::app::{App, LOADED, REQUESTED};
use super::desktop::{self, Pc};
use super::icons::{Icon, find_icon};

/// Nobody can own this name on the internet.
const PLACE: &str = "https://doorman.invalid/";
/// No name leads anywhere, so nothing that is built into the browser can reach the internet either.
const ARGUMENTS: &str = "--host-resolver-rules=\"MAP * ~NOTFOUND\" --disable-background-networking \
                         --disable-component-update --disable-features=msSmartScreenProtection";

/// The program behind all web views, which is a part of Windows.
pub struct Browser(ICoreWebView2Environment);

impl Browser {
    pub fn start() -> Result<Self> {
        let options = CoreWebView2EnvironmentOptions::default();
        // SAFETY: nothing else has the options yet.
        unsafe {
            options.set_additional_browser_arguments(ARGUMENTS.to_string());
            options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY);
        }
        let options = ICoreWebView2EnvironmentOptions::from(options);
        let folder = HSTRING::from(user_folder().join("WebView").as_path());
        let (sender, answer) = mpsc::channel();
        // SAFETY: this is the thread of the windows, and everything outlives the call.
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                Ok(CreateCoreWebView2EnvironmentWithOptions(None, &folder, &options, &handler)?)
            }),
            Box::new(move |result, browser| {
                let _ = sender.send(result.and(browser.ok_or_else(|| E_POINTER.into())));
                Ok(())
            }),
        )
        .map_err(error)?;
        answer.recv().unwrap_or_else(|_| Err(E_POINTER.into())).map(Self)
    }
}

pub struct WebView {
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    server: Rc<Server>,
}

impl WebView {
    /// In a window, which it fills. That gets a message for each request, and when a page is there.
    pub fn new(browser: &Browser, window: HWND, app: &Rc<App>) -> Result<Self> {
        let controller = browser.controller(window)?;
        // SAFETY: this is the thread of the windows.
        unsafe {
            let view = controller.CoreWebView2()?;
            leave_out_what_only_browsers_need(&view)?;
            let server = Rc::new(Server::new(browser, window, app));
            view.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            let requests = server.clone();
            let on_request = WebResourceRequestedEventHandler::create(Box::new(move |_, request| {
                request.map_or(Ok(()), |request| requests.note(request))
            }));
            let mut number = 0;
            view.add_WebResourceRequested(&on_request, &mut number)?;
            let target = window.0 as isize;
            let on_page = NavigationCompletedEventHandler::create(Box::new(move |_, _| post(target, LOADED)));
            view.add_NavigationCompleted(&on_page, &mut number)?;
            let this = Self { controller, view, server };
            this.fit(window)?;
            Ok(this)
        }
    }

    pub fn load(&self, address: &str) -> Result<()> {
        // SAFETY: this is the thread of the windows.
        unsafe { self.view.Navigate(&HSTRING::from(format!("{PLACE}{address}"))) }
    }

    /// After the window has got another size.
    pub fn fit(&self, window: HWND) -> Result<()> {
        let mut place = RECT::default();
        // SAFETY: this is the thread of the windows.
        unsafe {
            GetClientRect(window, &mut place)?;
            self.controller.SetBounds(place)
        }
    }

    /// A page that nobody sees rests.
    pub fn set_visible(&self, is_visible: bool) -> Result<()> {
        // SAFETY: this is the thread of the windows.
        unsafe { self.controller.SetIsVisible(is_visible) }
    }

    /// So that the keyboard works before the first click.
    pub fn focus(&self) -> Result<()> {
        // SAFETY: this is the thread of the windows.
        unsafe { self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) }
    }

    /// The color is what people see before the first page is there. The setting for the theme in WebView2 does nothing for a view
    /// that keeps nothing, so the pages hear about it as from the tools for developers.
    pub fn set_dark(&self, is_dark: bool) -> Result<()> {
        let (red, green, blue) = if is_dark { (0x1e, 0x1e, 0x20) } else { (0xff, 0xff, 0xff) };
        let theme = if is_dark { "dark" } else { "light" };
        let media = format!(r#"{{"features":[{{"name":"prefers-color-scheme","value":"{theme}"}}]}}"#);
        // SAFETY: this is the thread of the windows.
        unsafe {
            self.view.CallDevToolsProtocolMethod(w!("Emulation.setEmulatedMedia"), &HSTRING::from(media), None)?;
            let color = COREWEBVIEW2_COLOR { A: 0xff, R: red, G: green, B: blue };
            self.controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(color)
        }
    }

    pub fn server(&self) -> Rc<Server> {
        self.server.clone()
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        // SAFETY: this is the thread of the windows, and nobody uses it afterwards.
        let _ = unsafe { self.controller.Close() };
    }
}

impl Browser {
    /// It keeps nothing about the pages on the disk.
    fn controller(&self, window: HWND) -> Result<ICoreWebView2Controller> {
        let (sender, answer) = mpsc::channel();
        // SAFETY: this is the thread of the windows, and everything outlives the call.
        let (browser, options) = unsafe {
            let browser = self.0.cast::<ICoreWebView2Environment10>()?;
            let options = browser.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(true)?;
            (browser, options)
        };
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            // SAFETY: as above.
            Box::new(move |handler| unsafe {
                Ok(browser.CreateCoreWebView2ControllerWithOptions(window, &options, &handler)?)
            }),
            Box::new(move |result, controller| {
                let _ = sender.send(result.and(controller.ok_or_else(|| E_POINTER.into())));
                Ok(())
            }),
        )
        .map_err(error)?;
        answer.recv().unwrap_or_else(|_| Err(E_POINTER.into()))
    }
}

/// Such as saving passwords, printing, and asking Microsoft about each address. A right click only does something where there
/// is text to copy or to change.
unsafe fn leave_out_what_only_browsers_need(view: &ICoreWebView2) -> Result<()> {
    // SAFETY: this is the thread of the windows.
    unsafe {
        let settings = view.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
        let settings = settings.cast::<ICoreWebView2Settings8>()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsSwipeNavigationEnabled(false)?;
        settings.SetIsReputationCheckingRequired(false)?;
        let on_menu = ContextMenuRequestedEventHandler::create(Box::new(|_, menu| {
            let Some(menu) = menu else { return Ok(()) };
            let (mut can_change, mut has_text) = (BOOL::default(), BOOL::default());
            let target = menu.ContextMenuTarget()?;
            target.IsEditable(&mut can_change)?;
            target.HasSelection(&mut has_text)?;
            menu.SetHandled(!can_change.as_bool() && !has_text.as_bool())
        }));
        view.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(&on_menu, &mut 0)
    }
}

/// What the web view waits for.
struct Request {
    address: String,
    request: ICoreWebView2WebResourceRequestedEventArgs,
    waiting: ICoreWebView2Deferral,
}

/// Gives the web view the pages, and does everything else that they want.
pub struct Server {
    pages: Pages<Pc>,
    browser: ICoreWebView2Environment,
    window: HWND,
    app: Rc<App>,
    /// WebView2 can't wait for anything while it calls this program. So the requests have to wait until it has returned.
    new: RefCell<VecDeque<Request>>,
    /// Those that wait for an icon.
    for_icons: RefCell<HashMap<u64, Request>>,
    icons: (Sender<Icon>, Receiver<Icon>),
}

impl Server {
    fn new(browser: &Browser, window: HWND, app: &Rc<App>) -> Self {
        Self {
            pages: Pages::new(Profiles::new(rules_path()), Pc::new(window, app)),
            browser: browser.0.clone(),
            window,
            app: app.clone(),
            new: RefCell::default(),
            for_icons: RefCell::default(),
            icons: mpsc::channel(),
        }
    }

    fn note(&self, request: ICoreWebView2WebResourceRequestedEventArgs) -> Result<()> {
        let mut address = PWSTR::null();
        // SAFETY: this is the thread of the windows. Windows hands over a text, which goes back once.
        let request = unsafe {
            request.Request()?.Uri(&mut address)?;
            Request { address: take_pwstr(address), waiting: request.GetDeferral()?, request }
        };
        self.new.borrow_mut().push_back(request);
        post(self.window.0 as isize, REQUESTED)
    }

    /// Answers what has come since the last time. While a page waits for somebody's approval, this gets called again for others.
    pub fn answer_new(&self) {
        while let Ok(Icon { request, content_type, bytes }) = self.icons.1.try_recv() {
            let request = self.for_icons.borrow_mut().remove(&request);
            request.into_iter().for_each(|request| self.answer(request, content_type, &bytes));
        }
        while let Some(request) = self.next() {
            self.serve(request);
        }
    }

    fn next(&self) -> Option<Request> {
        self.new.borrow_mut().pop_front()
    }

    fn serve(&self, request: Request) {
        if !request.address.starts_with(PLACE) {
            return self.answer(request, "text/plain", b""); // nothing on a page leads there
        }
        match Wanted::by(&request.address) {
            Wanted::Window(page) => {
                self.answer(request, "text/plain", b"");
                self.app.show_window(&page);
            }
            Wanted::Pin => {
                self.answer(request, "text/plain", b"");
                self.app.toggle_pin();
            }
            Wanted::Close => {
                self.answer(request, "text/plain", b"");
                self.app.close_menu();
            }
            Wanted::Web(page) => {
                self.answer(request, "text/plain", b"");
                desktop::open(page);
            }
            Wanted::Licenses => {
                self.answer(request, "text/plain", b"");
                desktop::open_licenses();
            }
            wanted @ (Wanted::IconOfApp(_) | Wanted::IconOfSite(_)) => self.find_icon(request, wanted),
            Wanted::Page => {
                let PageAnswer { content_type, body } = self.pages.open(&request.address);
                self.answer(request, content_type, body.as_bytes());
            }
        }
    }

    /// In another thread, because a site can take a while.
    fn find_icon(&self, request: Request, of: Wanted) {
        let number = self.for_icons.borrow().keys().max().map_or(0, |last| last + 1);
        self.for_icons.borrow_mut().insert(number, request);
        let (sender, window) = (self.icons.0.clone(), self.window.0 as isize);
        find_icon(of, move |content_type, bytes| {
            let _ = sender.send(Icon { request: number, content_type, bytes });
            let _ = post(window, REQUESTED);
        });
    }

    fn answer(&self, Request { request, waiting, .. }: Request, content_type: &str, body: &[u8]) {
        let headers =
            format!("Content-Type: {content_type}; charset=utf-8\r\nCache-Control: {}", cache_control(content_type));
        // SAFETY: this is the thread of the windows. If the web view has left for another page, these calls do nothing.
        unsafe {
            let stream = SHCreateMemStream(Some(body));
            let response =
                self.browser.CreateWebResourceResponse(stream.as_ref(), 200, w!("OK"), &HSTRING::from(headers));
            let _ = response.and_then(|response| request.SetResponse(&response));
            let _ = waiting.Complete();
        }
    }
}

/// From any thread.
fn post(window: isize, message: u32) -> Result<()> {
    // SAFETY: the message goes to a window of this program, or nowhere if that has gone.
    unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0)) }
}

fn error(error: webview2_com::Error) -> Error {
    match error {
        webview2_com::Error::WindowsError(error) => error,
        other => Error::new(E_POINTER, other.to_string()),
    }
}
