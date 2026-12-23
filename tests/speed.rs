//! Limits on how fast apps exchange data with a site.

use doorman::{Action, Connection, Host, Rules, Speed, SpeedLimit};

fn connection(app: &str, host: &str) -> Connection {
    Connection { app: app.parse().unwrap(), host: Some(host.parse().unwrap()), address: "1.2.3.4:443".parse().unwrap() }
}

#[test]
fn a_speed_is_in_megabits_a_second() {
    for (text, bits) in [("1.1 Mbit/s", 1_100_000), ("0.7 Mbit/s", 700_000), ("20 Mbit/s", 20_000_000)] {
        let speed: Speed = text.parse().unwrap();
        assert_eq!((speed.bits_per_second(), speed.to_string().as_str()), (bits, text));
    }
    for wrong in
        ["", "1.1", "1.1 KB/s", "0 Mbit/s", "-1 Mbit/s", "nan Mbit/s", "0.001 Mbit/s", "1e9 Mbit/s", "1.1Mbit/s"]
    {
        assert!(wrong.parse::<Speed>().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_limit_is_a_line_in_the_file() {
    let file = "allow * *\nslow * *.googlevideo.com to 1.1 Mbit/s\nslow /Applications/My Sync.app * to 2 Mbit/s\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!(rules.to_string(), file);
    let limits: Vec<String> = rules.speed_limits().map(ToString::to_string).collect();
    assert_eq!(limits, ["* *.googlevideo.com to 1.1 Mbit/s", "/Applications/My Sync.app * to 2 Mbit/s"]);
    for wrong in ["slow *", "slow * *.a.com", "slow * *.a.com to", "slow * *.a.com to 5", "slow *.a.com to 5 Mbit/s"] {
        assert!(wrong.parse::<Rules>().is_err(), "{wrong:?}");
    }

    let faster: SpeedLimit = "* *.googlevideo.com to 2.5 Mbit/s".parse().unwrap();
    rules.add_speed_limit(faster.clone());
    assert_eq!(rules.speed_limits().count(), 2, "it replaces the other one");
    assert!(rules.remove_speed_limit(&faster.app, &faster.destination));
    assert!(!rules.remove_speed_limit(&faster.app, &faster.destination));
    assert_eq!(rules.to_string(), "allow * *\nslow /Applications/My Sync.app * to 2 Mbit/s\n");
}

#[test]
fn the_most_specific_limit_counts() {
    let text = "slow * *.fbcdn.net to 1 Mbit/s\nslow * video*.fbcdn.net to 2 Mbit/s\nslow /usr/bin/curl *.fbcdn.net to 3 Mbit/s\n";
    let rules: Rules = text.parse().unwrap();
    let speed =
        |app: &str, host: &str| rules.speed_limit_for(&connection(app, host), &[]).map(|limit| limit.speed.to_string());
    assert_eq!(speed("/usr/bin/nc", "scontent.xx.fbcdn.net").as_deref(), Some("1 Mbit/s"));
    assert_eq!(speed("/usr/bin/nc", "video.xx.fbcdn.net").as_deref(), Some("2 Mbit/s"));
    assert_eq!(speed("/usr/bin/curl", "scontent.xx.fbcdn.net").as_deref(), Some("3 Mbit/s"));
    assert_eq!(speed("/usr/bin/curl", "example.com"), None);
}

/// One speed for the videos of all streaming sites.
#[test]
fn streaming_sites_have_a_speed_of_their_own() {
    let file = "allow * *\nslow streaming to 1.1 Mbit/s\nslow * video*.fbcdn.net to 2 Mbit/s\nslow * * to 5 Mbit/s\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!((rules.to_string().as_str(), rules.speed_limits().count()), (file, 2));
    assert_eq!(rules.streaming_speed().unwrap().to_string(), "1.1 Mbit/s");
    let streaming = ["*.googlevideo.com", "video*.fbcdn.net"].map(|host| host.parse::<Host>().unwrap());
    let speed = |rules: &Rules, host: &str| {
        rules.speed_limit_for(&connection("/usr/bin/curl", host), &streaming).unwrap().speed.to_string()
    };
    assert_eq!(speed(&rules, "r1.googlevideo.com"), "1.1 Mbit/s", "it says more than the limit for everything");
    assert_eq!(speed(&rules, "video.xx.fbcdn.net"), "2 Mbit/s", "someone has set that one for this host");
    assert_eq!(speed(&rules, "example.com"), "5 Mbit/s");

    rules.set_streaming_speed(Some("2.5 Mbit/s".parse().unwrap()));
    assert_eq!(speed(&rules, "r1.googlevideo.com"), "2.5 Mbit/s");
    rules.set_streaming_speed(None);
    assert_eq!(speed(&rules, "r1.googlevideo.com"), "5 Mbit/s");
    assert_eq!(rules.to_string(), "allow * *\nslow * video*.fbcdn.net to 2 Mbit/s\nslow * * to 5 Mbit/s\n");
    assert!("slow streaming to fast".parse::<Rules>().is_err());
}

/// Otherwise it would open a door that another rule closes.
#[test]
fn a_limit_allows_nothing() {
    let rules: Rules = "block * *\nslow * *.googlevideo.com to 1.1 Mbit/s\n".parse().unwrap();
    assert_eq!(rules.decide(&connection("/usr/bin/curl", "r1.googlevideo.com")), Some(Action::Block));
    assert_eq!(rules.iter().count(), 1);
}
