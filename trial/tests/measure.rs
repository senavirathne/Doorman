use std::time::Duration;

use doorman_trial::measure::Delays;

#[test]
fn percentiles_and_losses() {
    let delays = Delays::new((1..=19).rev().map(Duration::from_millis).collect(), 20);
    assert_eq!((delays.percentile(50), delays.percentile(95), delays.percentile(100)), (10.0, 19.0, 19.0));
    assert_eq!(delays.lost(), 5.0);
    let one = Delays::new(vec![Duration::from_micros(1500)], 1);
    assert_eq!((one.percentile(50), one.percentile(95), one.lost()), (1.5, 1.5, 0.0));
    assert!(Delays::new(Vec::new(), 3).percentile(50).is_nan());
}
