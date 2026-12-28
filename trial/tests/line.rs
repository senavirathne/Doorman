use std::time::{Duration, Instant};

use doorman_trial::line::Line;

const MS: Duration = Duration::from_millis(1);

/// 1,000 bytes take a millisecond at 8 Mbit/s.
fn line(delay: Duration) -> Line {
    Line::new(8_000_000, delay)
}

#[test]
fn a_packet_arrives_after_its_time_on_the_line_and_the_delay() {
    let (mut line, start) = (line(20 * MS), Instant::now());
    line.enter(vec![1; 1000], start);
    assert_eq!(line.due(), Some(start + 21 * MS));
    assert_eq!(line.leave(start + 20 * MS), None);
    assert_eq!(line.leave(start + 21 * MS), Some(vec![1; 1000]));
    assert_eq!((line.leave(start + 100 * MS), line.due()), (None, None));
}

#[test]
fn packets_wait_for_those_before_them() {
    let (mut line, start) = (line(20 * MS), Instant::now());
    for number in 1..=3 {
        line.enter(vec![number; 1000], start);
    }
    assert_eq!(line.leave(start + 21 * MS), Some(vec![1; 1000]));
    assert_eq!(line.due(), Some(start + 22 * MS));
    assert_eq!(line.leave(start + 30 * MS), Some(vec![2; 1000]));
    assert_eq!(line.leave(start + 30 * MS), Some(vec![3; 1000]));
}

#[test]
fn a_line_that_was_idle_has_saved_no_time() {
    let (mut line, start) = (line(Duration::ZERO), Instant::now());
    line.enter(vec![1; 1000], start);
    line.enter(vec![2; 1000], start + 50 * MS);
    assert_eq!(line.leave(start + 50 * MS), Some(vec![1; 1000]));
    assert_eq!(line.due(), Some(start + 51 * MS));
}

/// As in a router. Senders learn from it that they are too fast.
#[test]
fn packets_that_would_wait_too_long_are_lost() {
    let (mut line, start) = (line(20 * MS), Instant::now());
    for _ in 0..200 {
        line.enter(vec![1; 1000], start);
    }
    assert!((49..=52).contains(&line.waiting()), "{}", line.waiting());
    assert_eq!(line.lost(), 200 - line.waiting() as u64);
}
