use std::sync::atomic::{AtomicBool, Ordering};

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags,
    NSEventType, NSFont, NSModalPanelWindowLevel, NSTextView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};

/// macOS's own question has no room for many changes, so people read them here before. Says whether they want to go on.
pub fn has_read(list: &str, main_thread: MainThreadMarker) -> bool {
    static ANSWER: AtomicBool = AtomicBool::new(false);
    match option_env!("TRIAL_LIST") {
        Some("b") => {
            NSApplication::sharedApplication(main_thread).finishLaunching();
            show(list, main_thread)
        }
        Some("c") => {
            let list = list.to_string();
            DispatchQueue::main().exec_async(move || {
                let main_thread = MainThreadMarker::new().expect("the main queue runs on the main thread");
                ANSWER.store(show(&list, main_thread), Ordering::Relaxed);
                let app = NSApplication::sharedApplication(main_thread);
                app.stop(None);
                let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                    NSEventType::ApplicationDefined, NSPoint::ZERO, NSEventModifierFlags::empty(), 0.0, 0, None, 0, 0, 0);
                app.postEvent_atStart(&event.expect("an event"), true);
            });
            NSApplication::sharedApplication(main_thread).run();
            ANSWER.load(Ordering::Relaxed)
        }
        _ => show(list, main_thread),
    }
}

fn show(list: &str, main_thread: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no icon in the Dock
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
