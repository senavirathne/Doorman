//! What went wrong in the firewall, for a report.

use std::fs;

use doorman::{Moment, Problems};

fn at(time: &str) -> Moment {
    format!("2026-12-25 {time}").parse().unwrap()
}

/// A problem can come back every second for hours.
#[test]
fn the_latest_problems_are_there_once() {
    let file = std::env::temp_dir().join(format!("doorman-problems-{}", std::process::id()));
    let problems = Problems::new(&file);
    assert!(problems.list().unwrap().is_empty());
    for (time, problem) in
        [("20:31:05", "can't save the data use:\nNo space"), ("20:31:06", "a bug"), ("20:31:07", "a bug")]
    {
        problems.add(at(time), problem).unwrap();
    }
    let [first, bug] = ["2026-12-25 20:31 can't save the data use: No space", "2026-12-25 20:31 a bug"];
    assert_eq!(problems.list().unwrap(), [first, bug]);
    problems.add(at("20:45:00"), "can't save the data use:\nNo space").unwrap();
    assert_eq!(problems.list().unwrap(), [bug, "2026-12-25 20:45 can't save the data use: No space"]);

    (0..100).for_each(|number| problems.add(at("21:00:00"), &format!("problem {number}")).unwrap());
    let list = Problems::new(&file).list().unwrap();
    assert_eq!((list.len(), list.last().unwrap().as_str()), (20, "2026-12-25 21:00 problem 99"));
    fs::remove_file(file).unwrap();
}
