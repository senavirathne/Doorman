//! What the app does while it waits for something slow: it goes on. Its windows show what happens, and people can click in them.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};
use std::{thread, vec};

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};

const TIME_BETWEEN_LOOKS: Duration = Duration::from_millis(50);
/// So many items go from one thread to the other at once.
const PART: usize = 2_000;
/// More have to wait until the app needs them, so that they don't fill the memory.
const PARTS_AHEAD: usize = 4;

/// Waits for something slow, such as someone's approval.
pub fn wait_for<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, main_thread: MainThreadMarker) -> T {
    let worker = thread::spawn(work);
    while !worker.is_finished() {
        handle_event(TIME_BETWEEN_LOOKS, main_thread);
    }
    worker.join().expect("the work doesn't panic")
}

/// Goes through many items, such as those of a long log, in another thread.
pub struct InBackground<T> {
    parts: Receiver<Vec<T>>,
    part: vec::IntoIter<T>,
    last_look: Instant,
    main_thread: MainThreadMarker,
}

impl<T: Send + 'static> InBackground<T> {
    pub fn new(mut items: impl Iterator<Item = T> + Send + 'static, main_thread: MainThreadMarker) -> Self {
        let (sender, parts) = sync_channel(PARTS_AHEAD);
        thread::spawn(move || {
            loop {
                let part: Vec<T> = items.by_ref().take(PART).collect();
                if part.is_empty() || sender.send(part).is_err() {
                    return; // that was all, or nobody wants more
                }
            }
        });
        Self { parts, part: Vec::new().into_iter(), last_look: Instant::now(), main_thread }
    }
}

impl<T> Iterator for InBackground<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        loop {
            if let Some(item) = self.part.next() {
                return Some(item);
            }
            if self.last_look.elapsed() >= TIME_BETWEEN_LOOKS {
                while handle_event(Duration::ZERO, self.main_thread) {}
                self.last_look = Instant::now();
            }
            match self.parts.recv_timeout(TIME_BETWEEN_LOOKS) {
                Ok(part) => self.part = part.into_iter(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

/// Waits for an event, but not for longer than this. Says whether there was one.
fn handle_event(patience: Duration, main_thread: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(main_thread);
    autoreleasepool(|_| {
        let end = NSDate::dateWithTimeIntervalSinceNow(patience.as_secs_f64());
        // SAFETY: this is a constant of Foundation.
        let mode = unsafe { NSDefaultRunLoopMode };
        let event = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&end), mode, true);
        event.inspect(|event| app.sendEvent(event)).is_some()
    })
}
