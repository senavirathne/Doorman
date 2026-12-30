use std::time::Duration;

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};

/// How the app goes on while it waits for something slow: it waits for an event for so long, and says whether there was one.
pub fn handle_events(main_thread: MainThreadMarker) -> impl Fn(Duration) -> bool {
    let app = NSApplication::sharedApplication(main_thread);
    move |patience| {
        autoreleasepool(|_| {
            let end = NSDate::dateWithTimeIntervalSinceNow(patience.as_secs_f64());
            // SAFETY: this is a constant of Foundation.
            let mode = unsafe { NSDefaultRunLoopMode };
            let event = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&end), mode, true);
            event.inspect(|event| app.sendEvent(event)).is_some()
        })
    }
}
