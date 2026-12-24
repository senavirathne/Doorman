use std::thread;

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};

/// In seconds.
const TIME_BETWEEN_LOOKS: f64 = 0.05;

/// Waits for something slow, such as someone's approval, while the app goes on: its windows show what happens, and people
/// can click in them.
pub fn wait_for<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, main_thread: MainThreadMarker) -> T {
    let app = NSApplication::sharedApplication(main_thread);
    let worker = thread::spawn(work);
    while !worker.is_finished() {
        autoreleasepool(|_| {
            let end = NSDate::dateWithTimeIntervalSinceNow(TIME_BETWEEN_LOOKS);
            // SAFETY: this is a constant of Foundation.
            let mode = unsafe { NSDefaultRunLoopMode };
            let event = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&end), mode, true);
            if let Some(event) = event {
                app.sendEvent(&event);
            }
        });
    }
    worker.join().expect("the work doesn't panic")
}
