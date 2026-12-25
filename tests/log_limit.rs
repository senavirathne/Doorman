//! When old connections go, what people get to know about that, and when.

use doorman::{Day, KeepLog, LogLimit, LogNotice, LogSize, Moment};

const NOW: Moment = Moment { day: Day { year: 2026, month: 12, day: 25 }, hour: 12, minute: 0, second: 0 };

fn day(text: &str) -> Day {
    text.parse().unwrap()
}

fn keep(text: &str) -> LogLimit {
    LogLimit::from(text.parse::<KeepLog>().unwrap_or_else(|_| panic!("{text}")))
}

/// So many megabytes on each of these days.
fn log(days: &[(&str, u64)]) -> LogSize {
    LogSize(days.iter().map(|(text, size)| (day(text), size * 1_000_000)).collect())
}

/// 2 MB on each day from the 1st of December on.
fn december() -> LogSize {
    LogSize((1..=25).map(|number| (Day { day: number, ..NOW.day }, 2_000_000)).collect())
}

#[test]
fn takes_any_time_and_any_size() {
    for (text, expected) in [
        ("30 days", "30 days"),
        ("1 day", "1 day"),
        ("2 weeks", "14 days"),
        ("6 months", "183 days"),
        ("12 months", "1 year"),
        ("365 days", "1 year"),
        ("5 years", "5 years"),
        ("1.5 days", "36 hours"),
        ("1 hour", "1 hour"),
        ("90 minutes", "90 minutes"),
        ("1000 years", "1000 years"),
        ("100 MB", "100 MB"),
        ("0.5 KB", "0.5 KB"),
        ("50 GB", "50 GB"),
        ("50 gb", "50 GB"),
        ("3 TB", "3 TB"),
        ("forever", "forever"),
    ] {
        let limit: KeepLog = text.parse().unwrap_or_else(|_| panic!("{text}"));
        assert_eq!(limit.to_string(), expected, "{text}");
        assert_eq!(expected.parse(), Ok(limit), "{expected}");
    }
    for wrong in
        ["0 days", "0 MB", "-1 days", "14", "days", "long", "", "100 MB a day", "NaN days", "inf GB", "3 apples"]
    {
        assert!(wrong.parse::<KeepLog>().is_err(), "{wrong}");
    }
}

/// People choose one, and the largest ready choice of the other is a safety net. A larger choice counts alone.
#[test]
fn one_limit_counts_and_the_other_is_a_safety_net() {
    let texts = |text: &str| {
        let limit = keep(text);
        (limit.rule(), limit.safety_net())
    };
    let net = |text: &str| Some(text.to_string());
    for (text, rule, safety_net) in [
        ("30 days", "Connections are deleted after 30 days.", net("The log never gets larger than 10 GB.")),
        ("1 year", "Connections are deleted after 1 year.", net("The log never gets larger than 10 GB.")),
        ("5 years", "Connections are deleted after 5 years.", None),
        (
            "100 MB",
            "The oldest connections are deleted once the log is larger than 100 MB.",
            net("Nothing stays longer than 1 year."),
        ),
        (
            "10 GB",
            "The oldest connections are deleted once the log is larger than 10 GB.",
            net("Nothing stays longer than 1 year."),
        ),
        ("50 GB", "The oldest connections are deleted once the log is larger than 50 GB.", None),
        ("forever", "Nothing is deleted. The log grows without end and can take a lot of disk space.", None),
    ] {
        assert_eq!(texts(text), (rule.to_string(), safety_net), "{text}");
    }
}

#[test]
fn a_file_remembers_the_choice() {
    let rules = std::env::temp_dir().join(format!("doorman-keep-log-{}.rules", std::process::id()));
    let file = rules.with_extension("keep-log");
    assert_eq!(LogLimit::load(&rules), keep("30 days"), "a new Doorman");
    for text in ["60 days", "2 GB", "forever"] {
        LogLimit::change(&rules, text.parse().unwrap()).unwrap();
        assert_eq!(LogLimit::load(&rules), keep(text), "the latest choice counts alone");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{text}\n"));
    }

    // Up to version 0.7.2, there were both, and an update changes nothing.
    std::fs::write(&file, "7 days\n1.5 GB\n").unwrap();
    let earlier = LogLimit::load(&rules);
    assert_eq!(
        (earlier.rule().as_str(), earlier.safety_net().as_deref()),
        ("Connections are deleted after 7 days.", Some("The log never gets larger than 1.5 GB."))
    );
    assert_eq!(earlier.choice, "7 days".parse().unwrap());
    LogLimit::change(&rules, "7 days".parse().unwrap()).unwrap();
    assert_eq!(LogLimit::load(&rules), keep("7 days"), "until someone chooses again");
    std::fs::write(&file, "from the future\n").unwrap();
    assert_eq!(LogLimit::load(&rules), keep("30 days"));
    std::fs::remove_file(file).unwrap();
}

#[test]
fn says_what_goes_next_and_when() {
    let state = |limit: &str, log: &LogSize| keep(limit).state(log, NOW);
    assert_eq!(state("30 days", &log(&[])), "The log is empty.");
    assert_eq!(
        state("30 days", &log(&[("2026-12-01", 3), ("2026-12-25", 2)])),
        "The log has 5.0 MB now. The oldest connections are from 1 December. They are deleted on 31 December."
    );
    assert_eq!(
        state("7 days", &log(&[("2026-12-19", 3), ("2026-12-25", 2)])),
        "The log has 5.0 MB now. The oldest connections are from 19 December. They are deleted tomorrow."
    );
    assert_eq!(
        state("1 day", &log(&[("2026-12-25", 2)])),
        "The log has 2.0 MB now. The oldest connections are from today. They are deleted tomorrow."
    );
    assert_eq!(state("12 hours", &log(&[("2026-12-25", 2)])), "The log has 2.0 MB now.");
    assert_eq!(
        state("1 year", &log(&[("2026-12-25", 2)])),
        "The log has 2.0 MB now. The oldest connections are from today. They are deleted on 25 December 2027."
    );
    assert_eq!(state("forever", &december()), "The log has 50.0 MB now. The oldest connections are from 1 December.");
}

/// How fast it fills up says about when that will be.
#[test]
fn says_how_full_the_log_is() {
    let state = |limit: &str, log: &LogSize| keep(limit).state(log, NOW);
    assert_eq!(
        state("100 MB", &december()),
        "The log has 50.0 MB now, so it is 50% full. The oldest connections are from 1 December. \
         They are deleted once it is full, probably around 19 January 2027."
    );
    assert_eq!(
        state("100 MB", &log(&[("2026-12-25", 5)])),
        "The log has 5.0 MB now, so it is 5% full. The oldest connections are from today. They are deleted once it is full.",
        "the first day says little about the next ones"
    );
    assert_eq!(
        state("100 GB", &december()),
        "The log has 50.0 MB now, so it is less than 1% full. The oldest connections are from 1 December. \
         They are deleted once it is full."
    );
    assert_eq!(
        state("10 GB", &december()),
        "The log has 50.0 MB now, so it is less than 1% full. The oldest connections are from 1 December. \
         They are deleted on 1 December 2027.",
        "the safety net comes first"
    );
}

#[test]
fn an_approval_says_what_a_change_deletes_and_when_the_log_can_get_large() {
    let change = |limit: &str, log: Option<&LogSize>| keep(limit).change_text(log, NOW);
    let days = log(&[("2026-12-01", 3), ("2026-12-10", 3), ("2026-12-20", 3), ("2026-12-25", 2)]);
    for (limit, expected) in [
        ("60 days", "delete connections from its log after 60 days"),
        ("7 days", "delete connections from its log after 7 days. That deletes those from 1 to 10 December now"),
        ("20 days", "delete connections from its log after 20 days. That deletes those from 1 December now"),
        ("12 hours", "delete connections from its log after 12 hours. That deletes those from 1 to 20 December now"),
        ("100 MB", "delete the oldest connections once its log is larger than 100 MB"),
        (
            "9 MB",
            "delete the oldest connections once its log is larger than 9 MB. That deletes those from 1 December now",
        ),
        (
            "1 MB",
            "delete the oldest connections once its log is larger than 1 MB. That deletes those from 1 to 20 December now, and a part of those from today",
        ),
        (
            "11 hours",
            "delete connections from its log after 11 hours. That deletes those from 1 to 20 December now, and a part of those from today",
        ),
        ("5 years", "delete connections from its log only after 5 years. The log can take a lot of disk space then"),
        (
            "50 GB",
            "delete the oldest connections only once its log is larger than 50 GB. The log can take a lot of disk space then",
        ),
        (
            "forever",
            "keep all connections and the data use of all apps and sites forever. The log then grows without end and can take a lot of disk space. It has 11.0 MB now",
        ),
    ] {
        assert_eq!(change(limit, Some(&days)), expected, "{limit}");
    }
    let two_years = log(&[("2025-11-30", 3), ("2026-12-10", 3), ("2026-12-25", 2)]);
    assert_eq!(
        change("7 days", Some(&two_years)),
        "delete connections from its log after 7 days. That deletes those from 30 November 2025 to 10 December now"
    );
    let old = log(&[("2026-12-01", 3)]);
    assert!(change("1 hour", Some(&old)).ends_with(" That deletes those from 1 December now"), "all of them");
    assert!(change("1 MB", Some(&old)).ends_with(" That deletes a part of those from 1 December now"));
    let unknown = "delete connections from its log after 7 days. That can delete connections now";
    assert_eq!(change("7 days", None), unknown, "while the firewall is off, nobody can tell");
    assert!(change("forever", None).ends_with("a lot of disk space"));
}

/// The first time that connections go, people get to know it before.
#[test]
fn a_notice_comes_in_time() {
    let notice = |limit: &str, log: &LogSize| keep(limit).notice(log, NOW.day, || Ok(100_000_000_000));
    let tomorrow = LogNotice::Tomorrow(day("2026-12-01"));
    assert_eq!(notice("26 days", &december()), None);
    assert_eq!(notice("25 days", &december()), Some(tomorrow.clone()), "a day ahead");
    assert_eq!(notice("20 days", &december()), Some(tomorrow.clone()), "or later, if this Mac was off");
    assert_eq!(notice("1 day", &log(&[("2026-12-25", 2)])), None, "whoever chooses this knows it");
    assert_eq!(notice("12 hours", &december()), None);
    assert_eq!(notice("56 MB", &december()), None);
    let almost_full = LogNotice::AlmostFull { size: 50_000_000, limit: 55_000_000 };
    assert_eq!(notice("55 MB", &december()), Some(almost_full.clone()), "from 90 percent on");
    let large = log(&[("2026-12-24", 5_000), ("2026-12-25", 4_100)]);
    assert_eq!(notice("30 days", &large), Some(LogNotice::AlmostFull { size: 9_100_000_000, limit: 10_000_000_000 }));

    assert_eq!(notice("forever", &december()), None);
    let full_disk = LogNotice::DiskAlmostFull { free: 4_200_000_000, size: 50_000_000 };
    let on_a_full_disk = |limit: &str| keep(limit).notice(&december(), NOW.day, || Ok(4_200_000_000));
    assert_eq!(on_a_full_disk("forever"), Some(full_disk.clone()));
    assert_eq!(on_a_full_disk("30 days"), None, "then the log isn't the reason");

    for (notice, title, text) in [
        (
            tomorrow,
            "Doorman deletes the oldest connections tomorrow",
            "They are from 1 December. Click to keep them longer, or to save them first.",
        ),
        (
            almost_full,
            "The log of connections is almost full",
            "It has 50.0 MB of 55.0 MB. Then Doorman deletes the oldest connections. Click to give it more space, or to save them first.",
        ),
        (
            full_disk,
            "The disk is almost full",
            "It has only 4.20 GB left. Doorman keeps every connection, which takes 50.0 MB so far. Click to change that.",
        ),
    ] {
        assert_eq!((notice.title().as_str(), notice.text(NOW).as_str()), (title, text));
        assert_eq!(notice.to_string().parse(), Ok(notice));
    }
}

/// `doorman keep-log` prints this.
#[test]
fn the_terminal_shows_the_same() {
    assert_eq!(
        keep("30 days").report(Some(&log(&[("2026-12-01", 3)])), NOW),
        "Connections are deleted after 30 days.\n\
         The log has 3.0 MB now. The oldest connections are from 1 December. They are deleted on 31 December.\n\
         The log never gets larger than 10 GB.\n"
    );
    assert_eq!(
        keep("forever").report(None, NOW),
        "Nothing is deleted. The log grows without end and can take a lot of disk space.\n\
         The firewall is off, so nobody can say how large the log is.\n"
    );
}
