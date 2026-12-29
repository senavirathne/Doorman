//! The report on the speed, from the saved results.

use doorman_trial::measure::{Delays, Load, Measurement};
use doorman_trial::report::{Results, Round, report};

fn delays(slow: f64) -> Delays {
    Delays { median: slow / 2.0, slow, sent: 500, lost: 0 }
}

fn load(download: f64, upload: f64) -> Load {
    Load { download, upload, standstill: 100.0, packets: delays(30.0) }
}

fn measurement() -> Measurement {
    Measurement {
        idle: delays(20.0),
        busy: delays(20.0),
        connecting: delays(20.0),
        new_connections: delays(40.0),
        page: delays(60.0),
        download: load(100.0, 0.0),
        upload: load(0.0, 100.0),
        both: Some(load(90.0, 90.0)),
        call: Some(load(90.0, 90.0)),
    }
}

/// Four rounds, changed by this.
fn results(change: impl Fn(&mut Measurement, usize)) -> Results {
    let rounds = (0..4).map(|round| {
        let (without, mut with) = (measurement(), measurement());
        change(&mut with, round);
        Round { without, with }
    });
    Results {
        machine: "Windows 11, 4 cores".into(),
        line: "100 Mbit/s, 10 ms each way".into(),
        rounds: rounds.collect(),
        idle_processor: 0.1,
        wakes: 10.0,
        memory: 20.0,
        processor: 5.0,
        for_a_gigabyte: 4.0,
    }
}

fn missed(change: impl Fn(&mut Measurement, usize)) -> Vec<String> {
    report("version", &[results(change)]).missed
}

#[test]
fn the_same_speed_meets_all_targets() {
    let report = report("abc123, run 5", &[results(|_, _| ())]);
    assert_eq!(report.missed, [] as [&str; 0]);
    assert!(report.text.contains("abc123, run 5") && report.text.contains("Windows 11, 4 cores"), "{}", report.text);
    assert!(report.text.contains("All targets are met"), "{}", report.text);
}

#[test]
fn each_target_counts() {
    assert_eq!(missed(|it, _| it.download.download = 94.0).len(), 1);
    assert_eq!(missed(|it, _| it.download.download = 96.0).len(), 0);
    assert_eq!(missed(|it, _| it.both = Some(load(90.0, 80.0))).len(), 1);
    assert_eq!(missed(|it, _| it.idle = delays(22.1)).len(), 1);
    assert_eq!(missed(|it, _| it.idle = delays(21.9)).len(), 0);
    for change in [
        |it: &mut Measurement| it.download.packets = delays(41.0),
        |it: &mut Measurement| it.upload.packets = delays(41.0),
        |it: &mut Measurement| it.both.as_mut().unwrap().packets = delays(41.0),
        |it: &mut Measurement| it.call.as_mut().unwrap().packets = delays(41.0),
        |it: &mut Measurement| it.busy = delays(31.0),
    ] {
        assert_eq!(missed(|it, _| change(it)).len(), 1);
    }
    let busy = Results { idle_processor: 0.6, ..results(|_, _| ()) };
    let report = report("", &[busy]);
    assert_eq!(report.missed.len(), 1);
    assert!(report.text.contains("1 target is missed") && report.text.contains("MISSED"), "{}", report.text);
}

/// The median of the rounds counts.
#[test]
fn one_slow_round_does_not_count() {
    assert_eq!(
        missed(|it, round| if round == 1 {
            it.download.download = 50.0
        })
        .len(),
        0
    );
    assert_eq!(
        missed(|it, round| if round != 1 {
            it.download.download = 50.0
        })
        .len(),
        1
    );
}

/// A packet or two more get lost by chance. So all rounds count together, and only a clear difference is a missed target.
#[test]
fn lost_packets_only_count_if_it_is_no_chance() {
    assert_eq!(missed(|it, round| it.upload.packets.lost = usize::from(round < 3)).len(), 0, "3 of 10,000");
    assert_eq!(missed(|it, _| it.upload.packets.lost = 5).len(), 1, "20 of 10,000");
}

/// Such as on a line that is too fast for the test network in both directions at once.
#[test]
fn what_was_not_measured_is_not_in_the_report() {
    let one_way = |it: &mut Measurement| (it.both, it.call) = (None, None);
    let mut results = results(|it, _| one_way(it));
    results.rounds.iter_mut().for_each(|round| one_way(&mut round.without));
    let report = report("", &[results]);
    assert!(report.missed.is_empty() && !report.text.contains("both"), "{}", report.text);
}
