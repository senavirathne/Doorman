use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationPolicy, NSFont, NSModalPanelWindowLevel,
    NSTextView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};

/// macOS's own question has no room for many changes, so people read them here before. Says whether they want to go on.
pub fn has_read(list: &str, main_thread: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no icon in the Dock
    app.finishLaunching(); // otherwise macOS doesn't let VoiceOver or other programs read the window
    let view = NSTextView::scrollableTextView(main_thread);
    view.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(480.0, 260.0)));
    let text = view.documentView().and_then(|view| view.downcast::<NSTextView>().ok());
    let text = text.expect("a scrollable text view has a text view");
    text.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
    text.setTextContainerInset(NSSize::new(4.0, 6.0));
    text.setString(&NSString::from_str(list));
    text.setEditable(false);

    let alert = NSAlert::new(main_thread);
    alert.setMessageText(ns_string!("Doorman is trying to make these changes"));
    alert.setInformativeText(ns_string!("Read them first. Then macOS asks for your fingerprint or password."));
    alert.setAccessoryView(Some(&view));
    alert.addButtonWithTitle(ns_string!("Continue…"));
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.window().setLevel(NSModalPanelWindowLevel); // above the windows of the app in front
    #[allow(deprecated)] // its successor needs macOS 14
    app.activateIgnoringOtherApps(true);
    alert.runModal() == NSAlertFirstButtonReturn
}
