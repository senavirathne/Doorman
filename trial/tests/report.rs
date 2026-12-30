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
    results_of(4, change)
}

fn results_of(rounds: usize, change: impl Fn(&mut Measurement, usize)) -> Results {
    let rounds = (0..rounds).map(|round| {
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

/// A fuller line makes everybody wait longer.
#[test]
fn answers_do_not_count_if_doorman_makes_the_transfer_much_faster() {
    let slower_answers = |it: &mut Measurement, faster: f64| {
        it.upload.upload *= faster;
        it.upload.packets = delays(45.0);
    };
    assert_eq!(missed(|it, _| slower_answers(it, 1.05)).len(), 1);
    assert_eq!(missed(|it, _| slower_answers(it, 1.5)).len(), 0);
    let text = report("", &[results(|it, _| slower_answers(it, 1.5))]).text;
    assert!(text.contains("+15.00 ms | below +10 ms | the transfer was 50 % faster |"), "{text}");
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

/// Two directions share a full line differently each time, also without Doorman.
#[test]
fn a_difference_only_counts_if_it_is_no_chance() {
    let change = |it: &mut Measurement, by: [f64; 8], round: usize| it.both.as_mut().unwrap().download += by[round];
    let varied = results_of(8, |it, round| change(it, [-20.0, 25.0, -8.0, -15.0, 10.0, -9.0, 30.0, -12.0], round));
    let report = report("", &[varied]);
    assert_eq!(report.missed, [] as [&str; 0]);
    assert!(report.text.contains("| -9.4 % | above -5 % | can be chance (52 %) |"), "{}", report.text);
    let always = results_of(8, |it, round| change(it, [-20.0, -7.0, -8.0, -15.0, -4.0, -9.0, -6.0, -12.0], round));
    assert_eq!(doorman_trial::report::report("", &[always]).missed.len(), 1);
    let slow = results_of(8, |it, round| it.idle = delays([25.0, 18.0, 24.0, 23.0, 17.0, 25.0, 23.0, 16.0][round]));
    assert_eq!(doorman_trial::report::report("", &[slow]).missed.len(), 0);
}

/// Four rounds can't tell what is chance. So it isn't an excuse there.
#[test]
fn with_few_rounds_each_difference_counts() {
    let change = |it: &mut Measurement, round: usize| it.download.download += [-20.0, 25.0, -8.0, -15.0][round];
    assert_eq!(missed(change).len(), 1);
}

/// So anyone can see whether it was one bad round.
#[test]
fn a_missed_target_shows_each_round() {
    let download = missed(|it, round| it.download.download = 80.0 + round as f64);
    assert!(download[0].ends_with(": 100, 100, 100, 100 without Doorman, 80, 81, 82, 83 with it"), "{download:?}");
    let answers = missed(|it, round| it.idle = delays(30.0 + round as f64 / 10.0));
    assert!(answers[0].ends_with(": 20, 20, 20, 20 without Doorman, 30, 30.1, 30.2, 30.3 with it"), "{answers:?}");
}

/// On a full line, packets get lost together. So one bad moment says nothing, but the same in most measurements does.
#[test]
fn lost_packets_only_count_if_it_is_no_chance() {
    let lose = |it: &mut Measurement, lost| {
        for load in [&mut it.download, &mut it.upload, it.both.as_mut().unwrap(), it.call.as_mut().unwrap()] {
            load.packets.lost = lost;
        }
    };
    assert_eq!(missed(|it, round| it.upload.packets.lost = if round == 1 { 90 } else { 0 }).len(), 0, "one bad moment");
    assert_eq!(missed(|it, _| lose(it, 1)).len(), 1, "16 of 8,000, one in each measurement");
    assert_eq!(missed(|it, round| lose(it, usize::from(round == 0))).len(), 0, "4 of 8,000");
}

/// Without Doorman, as many get lost in other rounds.
#[test]
fn losses_without_doorman_count_too() {
    let mut results = results(|it, round| it.download.packets.lost = 10 * (round % 2));
    for (number, round) in results.rounds.iter_mut().enumerate() {
        round.without.download.packets.lost = 9 * (1 - number % 2);
    }
    assert_eq!(report("", &[results]).missed.len(), 0, "20 with it, 18 without it");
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
