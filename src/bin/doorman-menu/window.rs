use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use doorman::{
    ACTIVITY_SOCKET, Activity, AppPath, BlocklistStatus, COUNTRIES, Connection, Countries, DayUse, Desktop,
    LoggedConnection, Moment, PageAnswer, Pages, Profiles, RULES, Router, Subject,
};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep, NSModalResponseOK, NSOpenPanel,
    NSPasteboard, NSPasteboardTypeString, NSSavePanel, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSData, NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest, NSURLResponse,
    ns_string,
};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration};

use super::administrator;

/// The window for profiles. A web view shows its pages. They come from this program, not from the internet.
pub struct Window {
    window: Retained<NSWindow>,
    web_view: Retained<WKWebView>,
    main_thread: MainThreadMarker,
}

impl Window {
    pub fn new(main_thread: MainThreadMarker) -> Self {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(780.0, 580.0));
        let web_view = web_view(frame, main_thread);
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable;
        // SAFETY: the window isn't released when it closes, so this can keep it.
        let window = unsafe {
            let buffered = NSBackingStoreType::Buffered;
            let window = NSWindow::alloc(main_thread);
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(window, frame, style, buffered, false);
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("Doorman"));
        window.setContentView(Some(&web_view));
        window.setContentMinSize(NSSize::new(480.0, 320.0));
        window.center();
        Self { window, web_view, main_thread }
    }

    /// Opens the window at an address, or brings it to the front. `?data` is the page about data use, and an
    /// empty address the profile in use.
    pub fn show(&self, address: &str) {
        load(&self.web_view, address);
        #[allow(deprecated)] // its successor needs macOS 14
        NSApplication::sharedApplication(self.main_thread).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
        self.window.makeFirstResponder(Some(&self.web_view)); // so that the keyboard works before the first click
    }
}

/// Shows Doorman's pages. They come from this program, not from the internet.
pub fn web_view(frame: NSRect, main_thread: MainThreadMarker) -> Retained<WKWebView> {
    let server = PageServer::new(main_thread);
    // SAFETY: this is the main thread, and WebKit has no scheme of this name.
    unsafe {
        let configuration = WKWebViewConfiguration::new(main_thread);
        let handler = ProtocolObject::from_ref(&*server);
        configuration.setURLSchemeHandler_forURLScheme(Some(handler), ns_string!("doorman"));
        WKWebView::initWithFrame_configuration(main_thread.alloc(), frame, &configuration)
    }
}

pub fn load(web_view: &WKWebView, address: &str) {
    let address = NSString::from_str(&format!("doorman://window/{address}"));
    let address = NSURL::URLWithString(&address).expect("a valid address");
    // SAFETY: this is the main thread.
    unsafe { web_view.loadRequest(&NSURLRequest::requestWithURL(&address)) };
}

/// The icon of the app in an address such as `doorman://window/icon?app=/Applications/Mail.app`, as a PNG.
fn icon(address: &str) -> Option<Retained<NSData>> {
    const POINTS: f64 = 64.0; // twice the size on the page, for sharp screens
    let (_, query) = address.split_once("/icon?")?;
    let (_, app) = form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == "app")?;
    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app));
    let mut frame = NSRect::new(NSPoint::ZERO, NSSize::new(POINTS, POINTS));
    // SAFETY: the frame outlives the call, and there are no hints or properties of a wrong type.
    unsafe {
        let image = image.CGImageForProposedRect_context_hints(&mut frame, None, None)?;
        let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
}

define_class!(
    // SAFETY: NSObject has no requirements for a subclass, and PageServer doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Pages<Mac>]
    struct PageServer;

    unsafe impl NSObjectProtocol for PageServer {}

    unsafe impl WKURLSchemeHandler for PageServer {
        /// Answers at once, so the web view has no time to stop the request.
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, _: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // SAFETY: this is the main thread, and the calls come in the order that WebKit asks for.
            unsafe {
                let Some(url) = task.request().URL() else { return };
                let address = url.absoluteString().map(|address| address.to_string()).unwrap_or_default();
                if address.ends_with("/open") {
                    // The link in the menu. The app's delegate opens the window.
                    let app = NSApplication::sharedApplication(self.mtm());
                    app.sendAction_to_from(sel!(openWindow:), None, None);
                }
                let (content_type, body) = match icon(&address) {
                    Some(icon) => ("image/png", icon),
                    None => {
                        let PageAnswer { content_type, body } = self.ivars().open(&address);
                        (content_type, NSData::with_bytes(body.as_bytes()))
                    }
                };
                let response = NSURLResponse::initWithURL_MIMEType_expectedContentLength_textEncodingName(
                    NSURLResponse::alloc(),
                    &url,
                    Some(&NSString::from_str(content_type)),
                    body.length().cast_signed(),
                    Some(ns_string!("utf-8")),
                );
                task.didReceiveResponse(&response);
                task.didReceiveData(&body);
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _: &WKWebView, _: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }
);

impl PageServer {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let pages = Pages::new(Profiles::new(RULES), Mac(main_thread));
        let this = Self::alloc(main_thread).set_ivars(pages);
        // SAFETY: this is how an NSObject is created.
        unsafe { msg_send![super(this), init] }
    }
}

/// The table takes a moment to read, so it stays.
static COUNTRIES_TABLE: OnceLock<Countries> = OnceLock::new();

struct Mac(MainThreadMarker);

impl Desktop for Mac {
    fn activity(&self) -> Option<Activity> {
        Activity::read(ACTIVITY_SOCKET).ok()
    }

    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String> {
        administrator::run(purpose, arguments, self.0)
    }

    fn change(&self, words: &[String]) -> Result<(), String> {
        doorman::change(ACTIVITY_SOCKET, words)
    }

    fn choose_app(&self) -> Option<AppPath> {
        let panel = NSOpenPanel::openPanel(self.0);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(ns_string!("/Applications"))));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        panel.URLs().firstObject()?.path()?.to_string().parse().ok()
    }

    fn connections(&self, days: u16) -> Option<Vec<LoggedConnection>> {
        LoggedConnection::read(ACTIVITY_SOCKET, days).ok()
    }

    fn data_history(&self, days: u16) -> Option<Vec<DayUse>> {
        DayUse::read(ACTIVITY_SOCKET, days).ok()
    }

    fn now(&self) -> Moment {
        Moment::now()
    }

    fn blocklists(&self) -> Vec<BlocklistStatus> {
        BlocklistStatus::read(ACTIVITY_SOCKET).unwrap_or_default()
    }

    fn listed(&self, connections: &[Connection]) -> Vec<Option<Subject>> {
        doorman::listed(ACTIVITY_SOCKET, connections).unwrap_or_default()
    }

    fn routers(&self) -> Vec<Router> {
        Router::read(ACTIVITY_SOCKET).unwrap_or_default()
    }

    fn countries(&self) -> &Countries {
        COUNTRIES_TABLE.get_or_init(|| Countries::load(COUNTRIES).unwrap_or_default())
    }

    fn copy(&self, text: &str) {
        let clipboard = NSPasteboard::generalPasteboard();
        clipboard.clearContents();
        // SAFETY: this is a constant of AppKit.
        clipboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    }

    fn paste(&self) -> Option<String> {
        // SAFETY: this is a constant of AppKit.
        let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?;
        Some(text.to_string())
    }

    fn open_file(&self) -> Result<Option<String>, String> {
        let panel = NSOpenPanel::openPanel(self.0);
        if panel.runModal() != NSModalResponseOK {
            return Ok(None);
        }
        let path = panel.URLs().firstObject().and_then(|url| url.path()).ok_or("There is no such file.")?;
        let text = fs::read(path.to_string()).map_err(|error| error.to_string())?;
        Ok(Some(String::from_utf8_lossy(&text).into_owned()))
    }

    fn folder(&self) -> PathBuf {
        doorman::user_folder()
    }

    fn save(&self, name: &str, contents: &str) -> Result<bool, String> {
        let panel = NSSavePanel::savePanel(self.0);
        panel.setNameFieldStringValue(&NSString::from_str(name));
        if panel.runModal() != NSModalResponseOK {
            return Ok(false);
        }
        let path = panel.URL().and_then(|url| url.path()).ok_or("There is no such place.")?;
        fs::write(path.to_string(), contents).map(|()| true).map_err(|error| error.to_string())
    }
}
