use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSPanel, NSScreen, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};
use objc2_web_kit::WKWebView;

/// The menu in a window of its own, so that someone can watch it while they work. It stays above other windows, on
/// every desktop, and a click in it doesn't take the focus from the app in front.
pub struct Pinned(Retained<NSPanel>);

impl Pinned {
    /// Takes the menu's view, with everything that is open in it. The delegate hears when someone closes it.
    pub fn new(
        view: &WKWebView,
        place: NSRect,
        delegate: &ProtocolObject<dyn NSWindowDelegate>,
        main_thread: MainThreadMarker,
    ) -> Self {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::UtilityWindow
            | NSWindowStyleMask::NonactivatingPanel;
        let (panel, buffered) = (NSPanel::alloc(main_thread), NSBackingStoreType::Buffered);
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(panel, place, style, buffered, false);
        // SAFETY: the panel isn't released when it closes, so this can keep it.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(ns_string!("Doorman live"));
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setContentMinSize(NSSize::new(340.0, 160.0));
        panel.setContentView(Some(view));
        panel.setDelegate(Some(delegate));
        panel.orderFrontRegardless();
        Self(panel)
    }

    pub fn is_open(&self) -> bool {
        self.0.isVisible()
    }

    pub fn close(self) {
        self.0.close();
    }
}

/// Where the menu goes that nobody has opened: below the right end of the menu bar.
pub fn corner(size: NSSize, main_thread: MainThreadMarker) -> NSRect {
    const MARGIN: f64 = 20.0;
    let screen = NSScreen::mainScreen(main_thread).map(|screen| screen.visibleFrame()).unwrap_or(NSRect::ZERO);
    let right = screen.origin.x + screen.size.width - size.width - MARGIN;
    let top = screen.origin.y + screen.size.height - size.height - 2.0 * MARGIN; // with room for the title
    NSRect::new(NSPoint::new(right, top), size)
}
