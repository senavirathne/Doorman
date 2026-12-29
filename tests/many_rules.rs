//! Thousands of rules and the largest block lists must not slow down connections. These tests measure that, so they need an
//! optimized build: `cargo test --release --test many_rules -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use doorman::{Action, Blocklist, Connection, Rules, Subject};

/// More than all public lists for ads and trackers have together.
const HOSTS: usize = 1_000_000;
const RULES: usize = 5_000;
const CONNECTIONS: usize = 20_000;

fn to(app: usize, host: &str) -> Connection {
    format!("/Applications/App {app}.app/Contents/MacOS/App {app}\t{host}\t198.51.100.1:443").parse().unwrap()
}

/// Says how long the slowest of the fastest 99 percent has taken.
fn measure(what: &str, connections: &[Connection], decide: impl Fn(&Connection)) -> Duration {
    let mut times: Vec<Duration> = connections
        .iter()
        .map(|connection| {
            let start = Instant::now();
            decide(connection);
            start.elapsed()
        })
        .collect();
    times.sort();
    let [half, most] = [50, 99].map(|percent| times[times.len() * percent / 100]);
    println!("{what}: half of the decisions within {half:?}, 99 % within {most:?}");
    most
}

/// How long something takes that Doorman does in the background, such as after an update of a list.
fn time<T>(what: &str, longest: Duration, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    println!("{what}: {:?}", start.elapsed());
    assert!(start.elapsed() < longest, "{what}: {:?}", start.elapsed());
    result
}

fn host(number: usize) -> String {
    format!("ads{number}.tracker{}.example", number % 5_000)
}

#[test]
#[ignore = "needs an optimized build"]
fn a_million_hosts_on_a_block_list() {
    let text: String = (0..HOSTS).map(|number| format!("0.0.0.0 {}\n", host(number))).collect();
    let list = time("Reading a million hosts", Duration::from_secs(5), || Blocklist::from(&*text));
    // Every other one is on the list.
    let connections: Vec<_> = (0..CONNECTIONS).map(|number| to(number % 50, &host(number * 100))).collect();
    let most = measure("A million hosts", &connections, |connection| {
        std::hint::black_box(list.find(connection, None));
    });
    assert!(most < Duration::from_micros(200), "{most:?}");
    for (number, connection) in connections.iter().enumerate() {
        let is_on_it = number * 100 < HOSTS;
        assert_eq!(list.find(connection, None), is_on_it.then_some(Subject::Place), "{connection:?}");
    }
}

#[test]
#[ignore = "needs an optimized build"]
fn five_thousand_rules() {
    let rule = |number: usize| {
        let app = number % 50;
        let action = if number.is_multiple_of(2) { "block" } else { "allow" };
        format!("{action} /Applications/App {app}.app site{number}.example\n")
    };
    let text: String = (0..RULES).map(rule).chain(["allow * *\n".into()]).collect();
    let rules: Rules = time("Reading 5,000 rules", Duration::from_secs(1), || text.parse().unwrap());
    let connections: Vec<_> =
        (0..CONNECTIONS).map(|number| to(number % 50, &format!("site{number}.example"))).collect();
    let most = measure("5,000 rules", &connections, |connection| {
        std::hint::black_box(rules.decide(connection));
    });
    assert!(most < Duration::from_millis(2), "{most:?}");
    for (number, connection) in connections.iter().enumerate() {
        let is_blocked = number < RULES && number.is_multiple_of(2);
        assert_eq!(rules.decide(connection), Some(if is_blocked { Action::Block } else { Action::Allow }), "{number}");
    }
}
