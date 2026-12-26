use std::cell::{OnceCell, RefCell};
use std::sync::Arc;
use std::time::Duration;
use std::{env, mem, thread};

use block2::DynBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use doorman::{Setting, Settings, Theme, user_folder};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy,
    NSApplicationDelegate, NSEvent, NSEventMask, NSImage, NSMenu, NSMenuItem, NSPopover, NSPopoverBehavior,
    NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength, NSViewController, NSWindowDelegate,
};
use objc2_foundation::{
    NSNotification, NSObjectNSThreadPerformAdditions, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString,
};
use objc2_user_notifications::{
    UNNotification, UNNotificationPresentationOptions, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use objc2_web_kit::WKWebView;

use super::news;
use super::pinned::{Pinned, corner};
use super::window::{Window, configuration, load, send};

/// Wide enough for a name, a switch and the options of a connection.
const SIZE: NSSize = NSSize::new(380.0, 500.0);

/// How the menu behaves, except while someone has to approve something.
const CLOSES_ON_CLICK_ELSEWHERE: NSPopoverBehavior = NSPopoverBehavior::Transient;

/// How often it looks for changes of the settings.
const TIME_BETWEEN_LOOKS: Duration = Duration::from_secs(2);

/// What launchd calls this program.
const SERVICE: &str = "com.local.doorman.menu";

/// Shows the icon. Never returns.
pub fn run() {
    let main_thread = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no icon in the Dock
    let controller = Controller::new(main_thread);
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    app.setMainMenu(Some(&shortcuts(main_thread)));
    watch_settings();
    if news::listen(controller.door(main_thread)) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    }
    app.run();
}

define_class!(
    // SAFETY: WKWebView has no requirements for a subclass, and MenuView doesn't implement Drop.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    struct MenuView;

    impl MenuView {
        /// The first click counts, even while something else has the focus, such as an alert.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl MenuView {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(());
        let frame = NSRect::new(NSPoint::ZERO, SIZE);
        // SAFETY: this is how a WKWebView is created.
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: &*configuration(main_thread)] }
    }
}

/// What belongs to the icon.
struct Menu {
    status_item: Retained<NSStatusItem>,
    popover: Retained<NSPopover>,
    /// What the popover shows.
    view: RefCell<Retained<WKWebView>>,
    pinned: RefCell<Option<Pinned>>,
    window: OnceCell<Window>,
}

/// A menu that nobody sees, because the app has no icon in the Dock. The window's shortcuts come from it.
fn shortcuts(main_thread: MainThreadMarker) -> Retained<NSMenu> {
    let edit = NSMenu::new(main_thread);
    for (title, method, key) in [
        ("Undo", sel!(undo:), "z"),
        ("Cut", sel!(cut:), "x"),
        ("Copy", sel!(copy:), "c"),
        ("Paste", sel!(paste:), "v"),
        ("Select All", sel!(selectAll:), "a"),
        ("Close", sel!(performClose:), "w"),
    ] {
        // SAFETY: these methods of AppKit take the item as their argument.
        unsafe {
            edit.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(method),
                &NSString::from_str(key),
            );
        }
    }
    let menu = NSMenu::new(main_thread);
    let item = NSMenuItem::new(main_thread);
    item.setSubmenu(Some(&edit));
    menu.addItem(&item);
    menu
}

define_class!(
    // SAFETY: NSObject has no requirements for a subclass, and Controller doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Menu]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSApplicationDelegate for Controller {
        /// launchd starts only the door. Someone who opens the app, such as after it has quit, wants to see something.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_launch(&self, _: &NSNotification) {
            if env::var("XPC_SERVICE_NAME").as_deref() != Ok(SERVICE) {
                self.show_window("");
            }
        }

        /// Someone has opened the app although it runs already. macOS says so after a click on a notification too, and then
        /// the window already shows the page of that one.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &NSApplication, _: bool) -> bool {
            match self.ivars().window.get() {
                Some(window) if window.is_open() => window.bring_to_front(),
                _ => self.show_window(""),
            }
            false
        }
    }

    unsafe impl NSWindowDelegate for Controller {
        /// Someone has closed the pinned menu with its own button.
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _: &NSNotification) {
            save_pin(false);
        }
    }

    unsafe impl UNUserNotificationCenterDelegate for Controller {
        /// Shows notifications also while Doorman is the app in front. Otherwise macOS keeps them back.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present_notification(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            present: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            present.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        /// Someone has clicked a notification.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn open_notification(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let app = response.notification().request().identifier();
            // SAFETY: the method takes a string. macOS doesn't promise that this is the main thread.
            unsafe { self.performSelectorOnMainThread_withObject_waitUntilDone(sel!(showApp:), Some(&app), false) };
            done.call(());
        }
    }

    impl Controller {
        /// Shows an app, or the page with this address.
        #[unsafe(method(showApp:))]
        fn show_app(&self, app: &NSString) {
            let app = app.to_string();
            if app.starts_with('?') {
                return self.show_window(&app);
            }
            let app = form_urlencoded::Serializer::new(String::new()).append_pair("app", &app).finish();
            self.show_window(&format!("?{app}#clicked"));
        }

        /// Someone has clicked the door.
        #[unsafe(method(toggleMenu:))]
        fn toggle_menu(&self, _: Option<&AnyObject>) {
            let Menu { status_item, popover, view, .. } = self.ivars();
            if popover.isShown() {
                return popover.close();
            }
            if self.is_pinned() {
                return self.pin(false);
            }
            let Some(button) = status_item.button(self.mtm()) else { return };
            load(&view.borrow(), "?menu");
            self.activate(); // so that a click elsewhere closes it
            popover.showRelativeToRect_ofView_preferredEdge(button.bounds(), &button, NSRectEdge::MinY);
        }

        /// Someone has clicked the pin.
        #[unsafe(method(pinMenu:))]
        fn pin_menu(&self, _: Option<&AnyObject>) {
            self.pin(!self.is_pinned());
        }

        /// Someone has changed something, such as with `doorman set pin on`.
        #[unsafe(method(followSettings:))]
        fn follow_settings(&self, _: Option<&AnyObject>) {
            let Settings { is_pinned, theme, .. } = Settings::load(&user_folder());
            let appearance = appearance(theme);
            NSApplication::sharedApplication(self.mtm()).setAppearance(appearance.as_deref());
            self.ivars().popover.setAppearance(appearance.as_deref()); // otherwise it looks like the menu bar
            if is_pinned != self.is_pinned() {
                self.pin(is_pinned);
            }
        }

        #[unsafe(method(keepMenuOpen:))]
        fn keep_menu_open(&self, _: Option<&AnyObject>) {
            self.ivars().popover.setBehavior(NSPopoverBehavior::ApplicationDefined);
        }

        #[unsafe(method(letMenuClose:))]
        fn let_menu_close(&self, _: Option<&AnyObject>) {
            let popover = &self.ivars().popover;
            popover.setBehavior(CLOSES_ON_CLICK_ELSEWHERE);
            if popover.isShown() {
                self.activate(); // macOS's question had the focus
            }
        }

        #[unsafe(method(openWindow:))]
        fn open_window(&self, _: Option<&AnyObject>) {
            self.show_window("");
        }
    }
);

impl Controller {
    fn is_pinned(&self) -> bool {
        self.ivars().pinned.borrow().as_ref().is_some_and(Pinned::is_open)
    }

    /// Moves the menu to a window of its own, or closes that one.
    fn pin(&self, is_wanted: bool) {
        let Menu { popover, view, pinned, .. } = self.ivars();
        if let Some(pinned) = pinned.take() {
            pinned.close();
        }
        save_pin(is_wanted);
        let Some(content) = popover.contentViewController().filter(|_| is_wanted) else { return };
        let menu = view.borrow().clone();
        let place = match menu.window().filter(|_| popover.isShown()) {
            Some(window) => window.convertRectToScreen(menu.convertRect_toView(menu.bounds(), None)),
            None => {
                load(&menu, "?menu");
                corner(SIZE, self.mtm())
            }
        };
        popover.setAnimates(false); // it would fade away without its view
        popover.close();
        popover.setAnimates(true);
        // The popover gets its next view first, because it takes the old one out of any window.
        let next = MenuView::new(self.mtm()).into_super();
        content.setView(&next);
        view.replace(next);
        pinned.replace(Some(Pinned::new(&menu, place, ProtocolObject::from_ref(self), self.mtm())));
    }

    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let view = MenuView::new(main_thread).into_super();
        let content = NSViewController::new(main_thread);
        content.setView(&view);
        let popover = NSPopover::new(main_thread);
        popover.setContentViewController(Some(&content));
        popover.setContentSize(SIZE);
        popover.setBehavior(CLOSES_ON_CLICK_ELSEWHERE);
        let menu = Menu {
            status_item,
            popover,
            view: RefCell::new(view),
            pinned: RefCell::default(),
            window: OnceCell::new(),
        };
        let this = Self::alloc(main_thread).set_ivars(menu);
        // SAFETY: this is how an NSObject is created.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let button = this.ivars().status_item.button(main_thread).expect("a status item has a button");
        show_state(&button, true);
        // SAFETY: this object lives as long as the app, and the method takes the button that calls it.
        unsafe {
            button.setTarget(Some(&this));
            button.setAction(Some(sel!(toggleMenu:)));
        }
        // Not when it's let go: after a long press, an open menu has closed by itself, and would open again.
        button.sendActionOn(NSEventMask::LeftMouseDown);
        this
    }

    /// From any thread, shows whether a profile is in use.
    fn door(&self, main_thread: MainThreadMarker) -> impl Fn(bool) + Send + 'static {
        let status_item = Arc::new(MainThreadBound::new(self.ivars().status_item.clone(), main_thread));
        move |is_on| {
            let status_item = status_item.clone();
            DispatchQueue::main().exec_async(move || {
                let main_thread = MainThreadMarker::new().expect("the main queue runs on the main thread");
                if let Some(button) = status_item.get(main_thread).button(main_thread) {
                    show_state(&button, is_on);
                }
            });
        }
    }

    /// Makes this the app in front.
    fn activate(&self) {
        #[allow(deprecated)] // its successor needs macOS 14
        NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
    }

    fn show_window(&self, address: &str) {
        self.ivars().popover.close();
        self.ivars().window.get_or_init(|| Window::new(self.mtm())).show(address);
    }
}

fn save_pin(is_pinned: bool) {
    let mut settings = Settings::load(&user_folder());
    settings.set(Setting::Pin(is_pinned));
    let _ = settings.save(&user_folder()); // then only the command doesn't know it
}

/// Tells the menu when someone changes the settings. Also at the start, so that a pinned menu comes back. The value itself
/// can be the same as at the last look, such as when someone closes the menu and a command pins it again at once.
fn watch_settings() {
    thread::spawn(|| {
        let mut last = None;
        loop {
            let last_change = Settings::last_change(&user_folder());
            if mem::replace(&mut last, last_change) != last_change {
                DispatchQueue::main().exec_async(|| {
                    let main_thread = MainThreadMarker::new().expect("the main queue runs on the main thread");
                    send(sel!(followSettings:), None, main_thread);
                });
            }
            thread::sleep(TIME_BETWEEN_LOOKS);
        }
    });
}

/// None for one like the rest of the Mac. The pages follow it too.
fn appearance(theme: Theme) -> Option<Retained<NSAppearance>> {
    // SAFETY: AppKit has had these names since macOS 10.14.
    let name = match theme {
        Theme::System => return None,
        Theme::Light => unsafe { NSAppearanceNameAqua },
        Theme::Dark => unsafe { NSAppearanceNameDarkAqua },
    };
    NSAppearance::appearanceNamed(name)
}

/// The door is dim while Doorman is off, so that nobody forgets it.
fn show_state(door: &NSStatusBarButton, is_on: bool) {
    door.setImage(symbol("door.left.hand.open", if is_on { "Doorman" } else { "Doorman is off" }).as_deref());
    door.setAppearsDisabled(!is_on);
}

/// One of the symbols that come with macOS.
fn symbol(name: &str, description: &str) -> Option<Retained<NSImage>> {
    let (name, description) = (NSString::from_str(name), NSString::from_str(description));
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, Some(&description))
}
