use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::{fs, io, ptr, thread};

use dispatch2::{DispatchQueue, MainThreadBound};
use doorman::{
    ACTIVITY_SOCKET, AppPath, Changes, Days, Desktop, InBackground, Log, LoggedConnection, Moment, NotChanged, Options,
    PageAnswer, Pages, Profiles, Question, Settings, Site, Wanted, image_type, read_text, rules_path, wait_for,
};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep, NSModalResponseOK, NSOpenPanel,
    NSPasteboard, NSPasteboardTypeString, NSSavePanel, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSBundle, NSData, NSDictionary, NSHTTPURLResponse, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLRequest, ns_string,
};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration};

use super::administrator;
use super::waiting::handle_events;

/// Only root can change it.
const PROGRAM: &str = "/Library/PrivilegedHelperTools/doorman";

/// The window for profiles. A web view shows its pages. They come from this program, not from the internet.
pub struct Window {
    window: Retained<NSWindow>,
    web_view: Retained<WKWebView>,
    main_thread: MainThreadMarker,
}

impl Window {
    pub fn new(main_thread: MainThreadMarker) -> Self {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(960.0, 640.0));
        // SAFETY: this is the main thread.
        let web_view =
            unsafe { WKWebView::initWithFrame_configuration(main_thread.alloc(), frame, &configuration(main_thread)) };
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
        window.setContentMinSize(NSSize::new(560.0, 320.0));
        window.center();
        Self { window, web_view, main_thread }
    }

    /// Opens the window at an address, or brings it to the front. `?data` is the page about data use, and an
    /// empty address the profile in use.
    pub fn show(&self, address: &str) {
        load(&self.web_view, address);
        self.bring_to_front();
    }

    pub fn is_open(&self) -> bool {
        self.window.isVisible()
    }

    /// With the page that it shows.
    pub fn bring_to_front(&self) {
        #[allow(deprecated)] // its successor needs macOS 14
        NSApplication::sharedApplication(self.main_thread).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
        self.window.makeFirstResponder(Some(&self.web_view)); // so that the keyboard works before the first click
    }
}

/// For a web view that shows Doorman's pages. They come from this program, not from the internet.
pub fn configuration(main_thread: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    let server = PageServer::new(main_thread);
    // SAFETY: this is the main thread, and WebKit has no scheme of this name.
    unsafe {
        let configuration = WKWebViewConfiguration::new(main_thread);
        let handler = ProtocolObject::from_ref(&*server);
        configuration.setURLSchemeHandler_forURLScheme(Some(handler), ns_string!("doorman"));
        configuration
    }
}

pub fn load(web_view: &WKWebView, address: &str) {
    let address = NSString::from_str(&format!("doorman://window/{address}"));
    let address = NSURL::URLWithString(&address).expect("a valid address");
    // SAFETY: this is the main thread.
    unsafe { web_view.loadRequest(&NSURLRequest::requestWithURL(&address)) };
}

type Task = ProtocolObject<dyn WKURLSchemeTask>;

/// The folder with the licenses of all that is in this app.
fn licenses() -> Option<Retained<NSURL>> {
    NSBundle::mainBundle().resourceURL()?.URLByAppendingPathComponent(ns_string!("Licenses"))
}

/// Has the app's delegate do something, maybe with a page.
pub fn send(action: Sel, page: Option<&str>, main_thread: MainThreadMarker) {
    let page = page.map(NSString::from_str);
    let page = page.as_deref().map(|page| -> &AnyObject { page });
    // SAFETY: the delegate has all methods that this is called with. Only `showPage:` uses the page, which is a text.
    unsafe { NSApplication::sharedApplication(main_thread).sendAction_to_from(action, None, page) };
}

/// An app's icon, as a PNG.
fn icon(app: &str) -> Option<Vec<u8>> {
    const POINTS: f64 = 64.0; // twice the size on the page, for sharp screens
    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(app));
    let mut frame = NSRect::new(NSPoint::ZERO, NSSize::new(POINTS, POINTS));
    // SAFETY: the frame outlives the call, and there are no hints or properties of a wrong type.
    let png = unsafe {
        let image = image.CGImageForProposedRect_context_hints(&mut frame, None, None)?;
        let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?
    };
    Some(png.to_vec())
}

/// macOS can take long to draw an icon, or never answer, so another thread waits for it. The page appears meanwhile.
static ICONS: LazyLock<Sender<(String, IconRequest)>> = LazyLock::new(|| {
    let (sender, requests) = mpsc::channel();
    thread::spawn(|| draw(requests));
    sender
});

struct IconRequest {
    task: MainThreadBound<Retained<Task>>,
    server: MainThreadBound<Retained<PageServer>>,
}

impl IconRequest {
    /// From any thread.
    fn answer(self, content_type: &'static str, icon: Vec<u8>) {
        DispatchQueue::main().exec_async(move || {
            let main_thread = MainThreadMarker::new().expect("the main queue runs on the main thread");
            self.server.get(main_thread).answer(self.task.get(main_thread), content_type, &icon);
        });
    }
}

fn draw(requests: Receiver<(String, IconRequest)>) {
    for (app, request) in requests {
        let icon = autoreleasepool(|_| icon(&app)).unwrap_or_default();
        request.answer("image/png", icon);
    }
}

/// The type of the letter that stands for a missing icon. No icon has it, because a drawing can be more than a picture.
const LETTER: &str = "image/svg+xml";

/// The site may take a while, so every icon has a thread of its own.
fn find(site: Site, request: IconRequest) {
    thread::spawn(move || match site.icon(ACTIVITY_SOCKET) {
        Some(icon) => request.answer(image_type(&icon).unwrap_or_default(), icon),
        None => request.answer(LETTER, site.letter().into_bytes()),
    });
}

struct Server {
    pages: Pages<Mac>,
    /// What the web view still waits for.
    waiting: RefCell<Vec<Retained<Task>>>,
}

define_class!(
    // SAFETY: NSObject has no requirements for a subclass, and PageServer doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Server]
    struct PageServer;

    unsafe impl NSObjectProtocol for PageServer {}

    unsafe impl WKURLSchemeHandler for PageServer {
        /// Answers at once, except for icons.
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, _: &WKWebView, task: &Task) {
            self.ivars().waiting.borrow_mut().push(task.retain());
            // SAFETY: this is the main thread.
            let url = unsafe { task.request() }.URL().and_then(|url| url.absoluteString());
            let address = url.map(|url| url.to_string()).unwrap_or_default();
            match Wanted::by(&address) {
                Wanted::Window(page) => self.act(task, sel!(showPage:), page),
                Wanted::Pin => self.act(task, sel!(pinMenu:), String::new()),
                Wanted::Web(page) => self.open(task, NSURL::URLWithString(&NSString::from_str(page))),
                Wanted::Licenses => self.open(task, licenses()),
                Wanted::IconOfSite(site) => find(site, self.icon_request(task)),
                Wanted::IconOfApp(app) => drop(ICONS.send((app, self.icon_request(task)))), // that thread never ends
                Wanted::Page => {
                    // Until this is there, the web view can have left for another page.
                    let PageAnswer { content_type, body } = self.ivars().pages.open(&address);
                    self.answer(task, content_type, body.as_bytes());
                }
            }
        }

        /// The web view no longer waits.
        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _: &WKWebView, task: &Task) {
            self.forget(task);
        }
    }
);

impl PageServer {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let pages = Pages::new(Profiles::new(rules_path()), Mac(main_thread));
        let this = Self::alloc(main_thread).set_ivars(Server { pages, waiting: RefCell::default() });
        // SAFETY: this is how an NSObject is created.
        unsafe { msg_send![super(this), init] }
    }

    /// Has the app's delegate do something, but only after the answer. It can end the web view that waits for that.
    fn act(&self, task: &Task, action: Sel, page: String) {
        self.answer(task, "text/plain", b"");
        DispatchQueue::main().exec_async(move || {
            let main_thread = MainThreadMarker::new().expect("the main queue runs on the main thread");
            send(action, Some(&page), main_thread);
        });
    }

    /// In the browser, or in Finder.
    fn open(&self, task: &Task, address: Option<Retained<NSURL>>) {
        if let Some(address) = address {
            NSWorkspace::sharedWorkspace().openURL(&address);
        }
        self.answer(task, "text/plain", b"");
    }

    fn icon_request(&self, task: &Task) -> IconRequest {
        let task = MainThreadBound::new(task.retain(), self.mtm());
        IconRequest { task, server: MainThreadBound::new(self.retain(), self.mtm()) }
    }

    /// Gives the web view what it has asked for, but only if it still waits. Otherwise WebKit would end the app.
    fn answer(&self, task: &Task, content_type: &str, body: &[u8]) {
        if !self.forget(task) {
            return;
        }
        // SAFETY: this is the main thread, and the calls come in the order that WebKit asks for.
        unsafe {
            let Some(url) = task.request().URL() else { return };
            let Some(response) = response(&url, content_type) else { return };
            task.didReceiveResponse(&response);
            task.didReceiveData(&NSData::with_bytes(body));
            task.didFinish();
        }
    }

    /// Says whether the web view still waited for it.
    fn forget(&self, task: &Task) -> bool {
        let mut waiting = self.ivars().waiting.borrow_mut();
        let before = waiting.len();
        waiting.retain(|other| !ptr::eq(&raw const **other, task));
        waiting.len() < before
    }
}

/// WebKit keeps what it may for as long as the app runs. Only an icon may stay: a page changes, and a site that has a
/// letter can have its icon later.
fn response(url: &NSURL, content_type: &str) -> Option<Retained<NSHTTPURLResponse>> {
    let is_icon = content_type.starts_with("image/") && content_type != LETTER;
    let cache = if is_icon { "max-age=31536000" } else { "no-store" };
    let header = NSDictionary::from_slices(
        &[ns_string!("Content-Type"), ns_string!("Cache-Control")],
        &[&*NSString::from_str(&format!("{content_type}; charset=utf-8")), &*NSString::from_str(cache)],
    );
    NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        url,
        200,
        Some(ns_string!("HTTP/1.1")),
        Some(&header),
    )
}

struct Mac(MainThreadMarker);

impl Mac {
    /// The firewall is off, or doesn't listen to this user. So macOS asks for the password of an administrator, as the
    /// command does.
    fn change_without_firewall(&self, words: &[String]) -> Result<bool, String> {
        let step = Options::parse(words).map_err(|error| error.to_string())?.step.real();
        let router = || Err(io::Error::other("the firewall is off"));
        let (rules, settings) = (rules_path(), Some(Settings::load(&self.folder())));
        let changes = Changes { rules: &rules, now: Moment::now(), router: &router, file: &read_text, settings };
        let question = Question::new(&step, &changes, None, "")?;
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let has_shown_list = matches!(step.command, doorman::Command::Import(_)); // on the page
        administrator::run(&question.for_password(has_shown_list)?, &words, self.0)
    }
}

impl Desktop for Mac {
    fn change(&self, words: &[String]) -> Result<bool, String> {
        let request = words.to_vec();
        send(sel!(keepMenuOpen:), None, self.0); // although people click in macOS's question
        let result = wait_for(move || doorman::change(ACTIVITY_SOCKET, &request), handle_events(self.0));
        send(sel!(letMenuClose:), None, self.0);
        match result {
            Ok(_) => Ok(true),
            Err(NotChanged::Cancelled) => Ok(false),
            Err(NotChanged::Unheard(_)) => self.change_without_firewall(words),
            Err(problem) => Err(problem.to_string()),
        }
    }

    fn start(&self) -> Result<(), String> {
        administrator::run("Doorman is trying to start its firewall.", &["start"], self.0).map(drop)
    }

    fn choose_app(&self) -> Option<AppPath> {
        let panel = NSOpenPanel::openPanel(self.0);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(ns_string!("/Applications"))));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        panel.URLs().firstObject()?.path()?.to_string().parse().ok()
    }

    fn connections(&self, days: Days) -> Option<Box<dyn Iterator<Item = LoggedConnection> + '_>> {
        Some(Box::new(InBackground::new(Log::read(ACTIVITY_SOCKET, days).ok()?, handle_events(self.0))))
    }

    fn output(&self, words: &[&str]) -> Result<String, String> {
        let words: Vec<String> = words.iter().map(ToString::to_string).collect();
        let output = wait_for(move || Command::new(PROGRAM).args(words).output(), handle_events(self.0));
        let output = output.map_err(|error| error.to_string())?;
        let [text, problem] = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        if output.status.success() { Ok(text) } else { Err(problem.trim().trim_start_matches("doorman: ").to_string()) }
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
        read_text(Path::new(&path.to_string())).map(Some).map_err(|error| error.to_string())
    }

    fn quit(&self) {
        NSApplication::sharedApplication(self.0).terminate(None);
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
