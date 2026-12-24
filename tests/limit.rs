//! How much data a profile may use, from when on, and until when.

use doorman::{Activity, Limit, LimitUse, Moment, NewLimit, Part, Period, Rules};

fn moment(text: &str) -> Moment {
    text.parse().unwrap()
}

#[test]
fn a_limit_is_a_line_in_the_file() {
    let limit: Limit = "500 MB a day".parse().unwrap();
    assert_eq!((limit.bytes, limit.period, limit.from, limit.until), (500_000_000, Period::Day, None, None));
    for text in [
        "500 MB a day",
        "1.5 GB a month",
        "1.234567891 GB a day",
        "1 GB from 2026-12-23 14:05 until 2026-12-24 14:05",
        "500 MB a day from 2026-12-23 14:05",
        "20 KB a month until 2027-03-01 00:00",
        "2 TB a day from 2026-12-23 14:05 until 2026-12-30 14:05",
    ] {
        assert_eq!(text.parse::<Limit>().unwrap().to_string(), text);
    }
    assert_eq!("0.5 GB a day".parse::<Limit>().unwrap().to_string(), "500 MB a day");
    for wrong in [
        "",
        "500 MB",
        "500 a day",
        "0 MB a day",
        "-1 GB a day",
        "nan GB a day",
        "1e30 TB a day",
        "5 GB a week",
        "5GB a day",
        "1 GB until 2026-12-24 14:05", // since when?
        "1 GB from 2026-12-23 14:05",  // until when?
        "1 GB a day until",
        "1 GB a day from now",
        "1 GB until 2026-12-24 14:05 from 2026-12-23 14:05",
    ] {
        assert!(wrong.parse::<Limit>().is_err(), "{wrong:?}");
    }
    let file = "allow * *\nlimit 5 GB a month\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!((rules.limit(), rules.to_string().as_str()), (Some("5 GB a month".parse().unwrap()), file));
    rules.set_limit(&Part::EVERYTHING, Some(limit));
    assert_eq!(rules.to_string(), "allow * *\nlimit 500 MB a day\n");
    rules.set_limit(&Part::EVERYTHING, None);
    assert_eq!(rules.to_string(), "allow * *\n");
}

/// What someone has used before comes on top.
#[test]
fn a_new_limit_counts_from_now_on() {
    let now = moment("2026-12-31 23:30:10");
    for (text, expected) in [
        ("500 MB a day", "500 MB a day from 2026-12-31 23:30:10"),
        ("1 GB for 30 min", "1 GB from 2026-12-31 23:30:10 until 2027-01-01 00:00"),
        ("1 GB for 3 h", "1 GB from 2026-12-31 23:30:10 until 2027-01-01 02:30"),
        ("1 GB for 1 day", "1 GB from 2026-12-31 23:30:10 until 2027-01-01 23:30"),
        ("0.5 GB for 60 days", "500 MB from 2026-12-31 23:30:10 until 2027-03-01 23:30"),
        ("1 GB until midnight", "1 GB from 2026-12-31 23:30:10 until 2027-01-01 00:00"),
        ("1 GB until 23:45", "1 GB from 2026-12-31 23:30:10 until 2026-12-31 23:45"),
        ("1 GB until 18:00", "1 GB from 2026-12-31 23:30:10 until 2027-01-01 18:00"),
        ("1 GB until 2027-01-05 12:00", "1 GB from 2026-12-31 23:30:10 until 2027-01-05 12:00"),
        ("5 GB a month for 7 days", "5 GB a month from 2026-12-31 23:30:10 until 2027-01-07 23:30"),
    ] {
        let limit = text.parse::<NewLimit>().unwrap_or_else(|_| panic!("{text}")).starting(now);
        assert_eq!(limit.to_string(), expected, "{text}");
        assert_eq!(expected.parse::<Limit>(), Ok(limit));
    }
    let again = "1 GB for 24 h".parse::<NewLimit>().unwrap();
    assert_ne!(again.starting(now), again.starting(moment("2026-12-31 23:30:40")), "one can use up a lot in a minute");
    for wrong in [
        "1 GB",
        "1 GB for",
        "1 GB for 0 h",
        "1 GB for 367 days",
        "1 GB for ever",
        "1 GB a week",
        "1 GB until",
        "1 GB until tomorrow",
        "1 GB until 25:00",
        "1 GB a day from 2026-12-23 14:05",
    ] {
        assert!(wrong.parse::<NewLimit>().is_err(), "{wrong:?}");
    }
}

/// Next to the one for everything.
#[test]
fn a_limit_can_be_for_one_site() {
    let file = "\
allow * *
limit 5 GB a month
limit site:youtube.com 500 MB a day
limit *.example.com 1 GB from 2026-12-23 14:05 until 2026-12-24 14:05
";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!((rules.to_string().as_str(), rules.limits().count()), (file, 3));
    assert_eq!(rules.limit(), Some("5 GB a month".parse().unwrap()), "that is the one for everything");
    let youtube: Part = "site:youtube.com".parse().unwrap();
    rules.set_limit(&youtube, Some("2 GB a month".parse().unwrap()));
    let sites: Vec<String> = rules.limits().map(|(part, limit)| format!("{part}: {limit}")).collect();
    assert_eq!(sites[2], "site:youtube.com: 2 GB a month", "it takes the place of the other one: {sites:?}");
    rules.set_limit(&youtube, None);
    rules.set_limit(&Part::EVERYTHING, None);
    assert_eq!(rules.to_string(), "allow * *\nlimit *.example.com 1 GB from 2026-12-23 14:05 until 2026-12-24 14:05\n");
    // In the file, a site can be written as in the command.
    let by_hand: Rules = "limit www.example.com 1 GB a day\nlimit YouTube 1 GB a day\n".parse().unwrap();
    assert_eq!(by_hand.to_string(), "limit site:example.com 1 GB a day\nlimit site:youtube.com 1 GB a day\n");
    for wrong in ["site:youtube.com", "site:youtube.com 500 MB", "youtube.com a day", "two words 500 MB a day"] {
        assert!(format!("limit {wrong}").parse::<Rules>().is_err(), "{wrong:?}");
    }
}

/// As for speeds, a line names the app and then a site, or `*` for any. An app's path can hold spaces.
#[test]
fn a_limit_can_be_for_one_app() {
    let file = "\
limit 5 GB a month
limit /Applications/Google Chrome.app * 1 GB a day from 2026-12-23 14:05:10
limit /Applications/Google Chrome.app site:youtube.com 500 MB a day
limit /Applications/Adobe* * 2 GB from 2026-12-23 14:05 until 2026-12-24 14:05
";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!((rules.to_string().as_str(), rules.limits().count()), (file, 4));
    let chrome: Part = "/Applications/Google Chrome.app *".parse().unwrap();
    assert!(rules.set_limit(&chrome, Some("2 GB a day".parse().unwrap())), "it takes the place of the other one");
    assert!(rules.set_limit(&chrome, None) && !rules.set_limit(&chrome, None));
    assert_eq!(
        rules.to_string(),
        file.replace("limit /Applications/Google Chrome.app * 1 GB a day from 2026-12-23 14:05:10\n", "")
    );
    let every_app: Rules = "limit * youtube.com 1 GB a day\nlimit * * 2 GB a day\n".parse().unwrap();
    assert_eq!(every_app.to_string(), "limit site:youtube.com 1 GB a day\nlimit 2 GB a day\n");
    for wrong in ["/Applications/Dropbox.app 1 GB a day", "/Applications/Dropbox.app *", "Dropbox.app * 1 GB a day"] {
        assert!(format!("limit {wrong}").parse::<Rules>().is_err(), "{wrong:?}");
    }
}

#[test]
fn activity_says_how_much_of_the_limits_is_used() {
    let text = "\
limit 400000000 500 MB a day
limit site:youtube.com 120000000 1 GB from 2026-12-23 14:05 until 2026-12-24 14:05
limit /Applications/Google Chrome.app * 90000000 1 GB a day
";
    let activity: Activity = text.parse().unwrap();
    let limit = "500 MB a day".parse().unwrap();
    assert_eq!(activity.limit(), Some(&LimitUse { part: Part::EVERYTHING, used: 400_000_000, limit }));
    let used: Vec<u64> = activity.limits.iter().map(|usage| usage.used).collect();
    assert_eq!(used, [400_000_000, 120_000_000, 90_000_000]);
    assert_eq!(activity.to_string(), text);
}
