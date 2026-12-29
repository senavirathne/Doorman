use doorman::{Activity, Connection, DataUse, Day, Destination, Moment, PlaceUse, RecentConnection, size};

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
    let text = "allow /usr/bin/curl example.com:443\t/bin/zsh < /sbin/launchd\nnew block /usr/bin/nc 192.168.8.1:80\nused 1 15 20 300 /Applications/Google Chrome.app\nat www.example.com 1 14 18 200 /Applications/Google Chrome.app\nat 203.0.113.7 0 1 2 100 /Applications/Google Chrome.app\nat - 0 0 0 5 /Applications/Google Chrome.app\nsession 2026-12-22 09:12:30\n";
    let activity: Activity = text.parse().unwrap();
    let recent = |rule: &str, started_by: &str, is_new| RecentConnection {
        rule: rule.parse().unwrap(),
        started_by: started_by.into(),
        is_new,
    };
    let curl = recent("allow /usr/bin/curl example.com:443", "/bin/zsh < /sbin/launchd", false);
    assert_eq!(activity.recent, [curl, recent("block /usr/bin/nc 192.168.8.1:80", "", true)]);
    let chrome = |speed, this_session, today, this_month| {
        let app = "/Applications/Google Chrome.app".parse().unwrap();
        DataUse { app, speed, this_session, today, this_month }
    };
    assert_eq!(activity.data, [chrome(1, 15, 20, 300)]);
    let place = |host: &str, data| PlaceUse { host: Some(host.parse::<Destination>().unwrap().host), data };
    let calls = PlaceUse { host: None, data: chrome(0, 0, 0, 5) };
    let places = [place("www.example.com", chrome(1, 14, 18, 200)), place("203.0.113.7", chrome(0, 1, 2, 100)), calls];
    assert_eq!(activity.places, places);
    assert_eq!(activity.session, Some("2026-12-22 09:12:30".parse().unwrap()));
    assert_eq!(activity.to_string(), text);
    assert!("used 1 20 300 /usr/bin/curl\n".parse::<Activity>().is_err());
}

#[test]
fn knows_the_time() {
    let (program, arguments): (_, &[_]) =
        if cfg!(windows) { ("powershell", &["Get-Date", "-Format", "yyyy-MM-dd"]) } else { ("date", &["+%Y-%m-%d"]) };
    let output = std::process::Command::new(program).args(arguments).output().unwrap().stdout;
    assert_eq!(Moment::now().day.to_string(), String::from_utf8(output).unwrap().trim());
}

/// It costs no mobile data.
#[test]
fn tells_the_local_network_from_the_internet() {
    let is_local = |address: &str| {
        let app = "/usr/bin/curl".parse().unwrap();
        Connection { app, host: None, address: address.parse().unwrap(), is_call: false }.is_local()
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
