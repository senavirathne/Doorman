use std::time::Duration;

use doorman_trial::measure::Delays;

#[test]
fn slow_is_what_95_percent_stay_below() {
    let delays = Delays::new((1..=19).rev().map(Duration::from_millis).collect(), 20);
    assert_eq!(delays, Delays { median: 10.0, slow: 19.0, sent: 20, lost: 1 });
    let one = Delays::new(vec![Duration::from_micros(1500)], 1);
    assert_eq!(one, Delays { median: 1.5, slow: 1.5, sent: 1, lost: 0 });
}

#[test]
fn without_any_answer_it_takes_forever() {
    assert_eq!(Delays::new(Vec::new(), 3), Delays { median: f64::INFINITY, slow: f64::INFINITY, sent: 3, lost: 3 });
}
