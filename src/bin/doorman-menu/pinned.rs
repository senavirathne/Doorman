use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSPanel, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::{NSRect, NSSize, ns_string};
use objc2_web_kit::WKWebView;

/// The menu in a window of its own, so that someone can watch it while they work. It stays above other windows, on
/// every desktop, and a click in it doesn't take the focus from the app in front.
pub struct Pinned(Retained<NSPanel>);

impl Pinned {
    /// Takes the menu's view, with everything that is open in it, and stays where that was on the screen.
    pub fn new(view: &WKWebView, place: NSRect, main_thread: MainThreadMarker) -> Self {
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
        panel.orderFrontRegardless();
        Self(panel)
    }

    /// Says whether it was still open. Someone can also close it with its own button.
    pub fn close(self) -> bool {
        let was_open = self.0.isVisible();
        self.0.close();
        was_open
    }
}
