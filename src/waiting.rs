//! What an app does while it waits for something slow: it goes on. Its windows show what happens, and people can click in them.
//! For that, it has a function that waits for an event for so long, handles it, and says whether there was one.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};
use std::{thread, vec};

const TIME_BETWEEN_LOOKS: Duration = Duration::from_millis(50);
/// So many items go from one thread to the other at once.
const PART: usize = 2_000;
/// More have to wait until the app needs them, so that they don't fill the memory.
const PARTS_AHEAD: usize = 4;

/// Waits for something slow, such as someone's approval.
pub fn wait_for<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    handle_event: impl Fn(Duration) -> bool,
) -> T {
    let worker = thread::spawn(work);
    while !worker.is_finished() {
        handle_event(TIME_BETWEEN_LOOKS);
    }
    worker.join().expect("the work doesn't panic")
}

/// Goes through many items, such as those of a long log, in another thread.
pub struct InBackground<T, F> {
    parts: Receiver<Vec<T>>,
    part: vec::IntoIter<T>,
    last_look: Instant,
    handle_event: F,
}

impl<T: Send + 'static, F: Fn(Duration) -> bool> InBackground<T, F> {
    pub fn new(mut items: impl Iterator<Item = T> + Send + 'static, handle_event: F) -> Self {
        let (sender, parts) = sync_channel(PARTS_AHEAD);
        thread::spawn(move || {
            loop {
                let part: Vec<T> = items.by_ref().take(PART).collect();
                if part.is_empty() || sender.send(part).is_err() {
                    return; // that was all, or nobody wants more
                }
            }
        });
        Self { parts, part: Vec::new().into_iter(), last_look: Instant::now(), handle_event }
    }
}

impl<T, F: Fn(Duration) -> bool> Iterator for InBackground<T, F> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        loop {
            if let Some(item) = self.part.next() {
                return Some(item);
            }
            if self.last_look.elapsed() >= TIME_BETWEEN_LOOKS {
                while (self.handle_event)(Duration::ZERO) {}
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
