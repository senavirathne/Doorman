//! An app goes on while it waits for something slow.

use std::cell::Cell;
use std::thread::sleep;
use std::time::{Duration, Instant};

use doorman::{InBackground, wait_for};

/// Such as someone's approval, which can take a minute.
#[test]
fn an_app_handles_events_while_it_waits() {
    let events = Cell::new(0);
    let handle_event = |patience| {
        sleep(patience);
        events.update(|count| count + 1);
        true
    };
    let start = Instant::now();
    let work = || {
        sleep(Duration::from_millis(300));
        "done"
    };
    assert_eq!(wait_for(work, handle_event), "done");
    assert!(events.get() >= 3 && start.elapsed() < Duration::from_secs(2), "{}", events.get());
}

/// Such as the log of a month.
#[test]
fn many_items_arrive_whole_and_in_order() {
    let items: Vec<u32> = InBackground::new(0..50_000, |_| false).collect();
    assert!(items.iter().copied().eq(0..50_000), "{} items", items.len());
    assert_eq!(InBackground::new(0..0, |_| false).count(), 0);
}

#[test]
fn an_app_handles_events_while_the_items_come_slowly() {
    let events = Cell::new(0);
    let slow = (0..4_001).inspect(|number| {
        if number % 2_000 == 0 {
            sleep(Duration::from_millis(150))
        }
    });
    let handle_event = |_| {
        events.update(|count| count + 1);
        events.get() % 2 == 0 // there is one each time, and then no other
    };
    assert_eq!(InBackground::new(slow, handle_event).count(), 4_001);
    assert!(events.get() >= 4, "{}", events.get());
}
