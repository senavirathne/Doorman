use doorman::{Activity, Connection, DataUse, Day, Limit, Moment, Period, Rules, size};

#[test]
fn sizes_read_as_in_the_finder() {
    let sizes = [
        (0, "0 B"),
        (999, "999 B"),
        (1_000, "1 KB"),
        (12_499, "12 KB"),
        (999_500, "1.0 MB"),
        (3_449_000, "3.4 MB"),
        (210_300_000, "210.3 MB"),
        (999_960_000, "1.00 GB"),
        (1_254_000_000, "1.25 GB"),
        (2_000_000_000_000, "2.00 TB"),
    ];
    for (bytes, text) in sizes {
        assert_eq!(size(bytes), text);
    }
}

#[test]
fn a_day_is_also_the_name_of_a_file() {
    let day = Day { year: 2026, month: 1, day: 9 };
    assert_eq!(day.to_string(), "2026-01-09");
    assert_eq!("2026-01-09".parse(), Ok(day));
    for wrong in ["", "2026-01", "2026-13-01", "2026-00-01", "2026-01-32", "2026-01-09.new", "x-01-09"] {
        assert!(wrong.parse::<Day>().is_err(), "{wrong:?}");
    }
    assert!(day < Day { year: 2026, month: 2, day: 1 });
}

#[test]
fn activity_is_one_line_for_each_connection_and_app() {
    let text = "allow /usr/bin/curl example.com:443\t/bin/zsh < /sbin/launchd\nblock /usr/bin/nc 192.168.8.1:80\nused 1 15 20 300 /Applications/Google Chrome.app\nsession 2026-12-22 09:12:30\n";
    let activity: Activity = text.parse().unwrap();
    let recent: Vec<_> = activity.recent.iter().map(|recent| (recent.rule.to_string(), &*recent.started_by)).collect();
    let expected =
        [("allow /usr/bin/curl example.com:443", "/bin/zsh < /sbin/launchd"), ("block /usr/bin/nc 192.168.8.1:80", "")];
    assert_eq!(recent, expected.map(|(rule, started_by)| (rule.to_string(), started_by)));
    let app = "/Applications/Google Chrome.app".parse().unwrap();
    assert_eq!(activity.data, [DataUse { app, last_second: 1, this_session: 15, today: 20, this_month: 300 }]);
    assert_eq!(activity.session, Some("2026-12-22 09:12:30".parse().unwrap()));
    assert_eq!(activity.to_string(), text);
    assert!("used 1 20 300 /usr/bin/curl\n".parse::<Activity>().is_err());
}

#[test]
fn knows_the_time() {
    let day = String::from_utf8(std::process::Command::new("date").arg("+%Y-%m-%d").output().unwrap().stdout).unwrap();
    assert_eq!(Moment::now().day.to_string(), day.trim());
}

/// It costs no mobile data.
#[test]
fn tells_the_local_network_from_the_internet() {
    let is_local = |address: &str| {
        let app = "/usr/bin/curl".parse().unwrap();
        Connection { app, host: None, address: address.parse().unwrap() }.is_local()
    };
    for address in
        ["192.168.8.1:80", "10.0.0.2:445", "172.16.3.4:22", "169.254.1.1:80", "[fe80::1]:80", "[fd12::1]:445"]
    {
        assert!(is_local(address), "{address}");
    }
    for address in ["93.184.216.34:443", "172.32.0.1:443", "[2606:4700::1111]:443"] {
        assert!(!is_local(address), "{address}");
    }
}

#[test]
fn a_limit_is_an_amount_for_a_day_or_a_month() {
    let limit: Limit = "500 MB a day".parse().unwrap();
    assert_eq!((limit.bytes, limit.period), (500_000_000, Period::Day));
    for text in ["500 MB a day", "1.5 GB a month", "20 KB a day", "2 TB a month", "1.234567891 GB a day"] {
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
    ] {
        assert!(wrong.parse::<Limit>().is_err(), "{wrong:?}");
    }
    let file = "allow * *\nlimit 5 GB a month\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!((rules.limit(), rules.to_string().as_str()), (Some("5 GB a month".parse().unwrap()), file));
    rules.set_limit(Some(limit));
    assert_eq!(rules.to_string(), "allow * *\nlimit 500 MB a day\n");
    rules.set_limit(None);
    assert_eq!(rules.to_string(), "allow * *\n");
}

#[test]
fn activity_says_how_much_of_the_limit_is_used() {
    let text = "limit 400000000 500 MB a day\n";
    let activity: Activity = text.parse().unwrap();
    let limit = activity.limit.as_ref().unwrap();
    assert_eq!((limit.used, limit.limit.to_string().as_str()), (400_000_000, "500 MB a day"));
    assert_eq!(activity.to_string(), text);
}
