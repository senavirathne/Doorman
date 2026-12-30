//! What the `doorman` command shows.

use doorman::{
    Activity, BlocklistStatus, Countries, DayUse, ListSource, LoggedConnection, OS, Obstacle, OwnList, Profile,
    Profiles, Protection, Purpose, Router, RuleUses, Rules, SpeedUnit, Status, blocklists_text, by_country,
    countries_csv, coverage_text, data_of_days_csv, data_of_hosts_text, data_text, rule_uses_text, summarize,
};

const ACTIVITY: &str = "\
asks allow /Applications/Google Chrome.app example.com
block /Applications/Google Chrome.app ad.doubleclick.net:443
allow /usr/bin/curl 192.168.8.1:80\t/Users/me/router.sh (/bin/bash) < /usr/sbin/cron
session 2026-12-22 09:12:30
used 1100000 12300000 210300000 1254000000 /Applications/Google Chrome.app
used 0 0 5000 5000 /usr/bin/curl
limit 210305000 500 MB a day
limit site:youtube.com 120000000 1 GB a month
limit /Applications/Google Chrome.app * 210300000 1 GB a day
limit /Applications/Google Chrome.app site:youtube.com 90000000 500 MB a day
";

#[test]
fn the_status_says_what_is_in_use() {
    let file = std::env::temp_dir().join(format!("doorman-status-{}", std::process::id()));
    std::fs::write(&file, "allow * *\nlimit 500 MB a day\n").unwrap();
    let profile = &Profiles::new(&file).list().unwrap()[0];
    std::fs::remove_file(file).unwrap();
    let blocklists = ["My ads", "https://example.com/ads.txt"].map(|source| source.parse::<ListSource>().unwrap());
    let (activity, router) = (ACTIVITY.parse::<Activity>().unwrap(), "a4:91:b1:00:11:22".parse::<Router>().unwrap());
    let status = Status {
        profile,
        activity: Some(&activity),
        blocklists: &blocklists,
        routers: &[router],
        speed_unit: SpeedUnit::Bits,
    };
    let expected = "\
Doorman is on, with the profile Default (block-list, 500 MB a day).
Data: 210.3 MB today, 8.8 Mbit/s now
Limit: 210.3 MB of 500.0 MB used today
Limit for YouTube: 120.0 MB of 1.00 GB used this month
Limit for Google Chrome: 210.3 MB of 1.00 GB used today
Limit for YouTube in Google Chrome: 90.0 MB of 500.0 MB used today
Blocklists: My ads, https://example.com/ads.txt
Network: a4:91:b1:00:11:22

Doorman waits for an answer. Allow or block it in the alert on the screen, or with a command such as:
  doorman allow '/Applications/Google Chrome.app' example.com

The latest connections, the newest first:
  block /Applications/Google Chrome.app ad.doubleclick.net:443
  allow /usr/bin/curl 192.168.8.1:80 (started by router.sh, cron)
";
    assert_eq!(status.to_string(), expected);
    let again = ACTIVITY.replace("\nblock ", "\nnew block ")
        + "new block /usr/bin/curl a.com:80\nnew block /usr/bin/curl a.com:443\n";
    let activity = again.parse::<Activity>().unwrap();
    let trying = "
These keep trying, although Doorman blocks them. This would allow them:
  doorman allow '/Applications/Google Chrome.app' ad.doubleclick.net
  doorman allow /usr/bin/curl a.com

The latest connections";
    let text = Status { activity: Some(&activity), ..status }.to_string();
    assert!(text.contains(trying), "{text}");

    let activity = Activity { protection: Protection::OnlyApps(Obstacle::Sharing), ..activity };
    let less = Status { activity: Some(&activity), ..status }.to_string();
    let expected = "Doorman can only block apps now. This PC shares its internet connection. So your rules for sites, \
                    speeds and data don’t work until you turn that off.";
    assert_eq!(less.lines().nth(1), Some(expected));

    let off = Status { activity: None, ..status }.to_string();
    assert!(off.starts_with("Doorman isn’t running, so every app can connect."), "{off}");
    let not_in_use = Profile { is_in_use: false, ..profile.clone() };
    let off = Status { profile: &not_in_use, ..status }.to_string();
    let expected = "Doorman is off, because no profile is in use. Every app can connect. “doorman on” uses the profile Default (block-list, 500 MB a day) again.\n";
    assert_eq!(off, expected);
}

#[test]
fn shows_the_data_of_each_app() {
    let expected = "\
This session began at 2026-12-22 09:12:30.
   12.3 MB this session   210.3 MB today    1.25 GB this month  /Applications/Google Chrome.app
       0 B this session       5 KB today       5 KB this month  /usr/bin/curl
";
    assert_eq!(data_text(&ACTIVITY.parse().unwrap()), expected);
    let days = ["2026-12-20 44000000 /Applications/A, B.app", "2026-12-21 5000 /usr/bin/curl"];
    let days: Vec<DayUse> = days.iter().map(|day| day.parse().unwrap()).collect();
    let expected = "day,app,bytes\n2026-12-20,\"/Applications/A, B.app\",44000000\n2026-12-21,/usr/bin/curl,5000\n";
    assert_eq!(data_of_days_csv(&days), expected);
}

/// What uses the network now comes first.
#[test]
fn shows_the_data_of_each_host() {
    let places = "\
at www.example.com 0 2000000 200000000 1200000000 /Applications/Google Chrome.app
at rr3---sn-a.googlevideo.com 1000000 10000000 10000000 10000000 /Applications/Google Chrome.app
at - 0 0 50000000 50000000 /Applications/FaceTime.app
";
    let activity = (ACTIVITY.to_string() + places).parse().unwrap();
    let expected = "\
This session began at 2026-12-22 09:12:30.
  8.0 Mbit/s now    10.0 MB this session    10.0 MB today    10.0 MB this month  rr3---sn-a.googlevideo.com  /Applications/Google Chrome.app
    0 Mbit/s now     2.0 MB this session   200.0 MB today    1.20 GB this month  www.example.com  /Applications/Google Chrome.app
    0 Mbit/s now        0 B this session    50.0 MB today    50.0 MB this month  Calls, games etc.  /Applications/FaceTime.app
";
    assert_eq!(data_of_hosts_text(&activity, SpeedUnit::Bits), expected);
}

fn log() -> Vec<LoggedConnection> {
    let lines = [
        "2026-12-21 09:00:00|1|allow|/usr/bin/curl|-|x.ads.com|1.2.3.4:443|-|0|0",
        "2026-12-22 09:00:00|1|allow|/usr/bin/curl|-|x.ads.com|1.2.3.4:443|-|0|0",
        "2026-12-22 10:00:00|1|allow|/usr/libexec/nsurlsessiond|-|y.ads.com|1.2.3.5:443|-|0|0",
        "2026-12-22 11:00:00|1|allow|/Applications/Mail.app/Contents/MacOS/Mail|-|example.com|1.2.3.6:443|-|0|0",
    ];
    lines.iter().map(|line| line.replace('|', "\t").parse().unwrap()).collect()
}

/// The numbers of the map.
#[test]
fn shows_the_countries() {
    // Everything from 1.0.0.0 to 1.2.3.5 is in Sri Lanka, and the rest up to 1.255.255.255 in Germany.
    let countries = Countries::from(&b"\0\0\0\x03\x01\0\0\0LK\x01\x02\x03\x06DE\x02\0\0\0\0\0"[..]);
    let mut log = log();
    (log[3].sent, log[3].received) = (1_000, 200);
    let expected = "\
country,programs,connections,bytes
Sri Lanka,\"curl, nsurlsessiond\",3,0
Germany,Mail,1,1200
";
    assert_eq!(countries_csv(&by_country(&summarize(log), &countries)), expected);
}

#[test]
fn shows_how_often_each_rule_was_used() {
    let rules: Rules = "allow * *\nblock /usr/bin/curl *.ads.com\nblock /Applications/Old.app *\n".parse().unwrap();
    let expected = "\
connections  last        rule
      never  -           block /Applications/Old.app *
          2  2026-12-22  allow * *
          2  2026-12-22  block /usr/bin/curl *.ads.com
";
    assert_eq!(rule_uses_text(&RuleUses::of(&rules, log()).list(&rules)), expected);
}

#[test]
fn shows_what_a_list_would_have_blocked() {
    let list = OwnList::from("ads.com  # ads\nexample.org\nhttps://example.com/ads\n");
    let expected = format!(
        "\
It covers 3 of the 4 connections of the last 30 days.

connections  entry
          3  ads.com  # ads
             by curl
             by parts of {OS}: nsurlsessiond
      never  example.org
Line 3 can't be used: https://example.com/ads
  HTTPS hides everything after the host. To block the whole site, write example.com.
"
    );
    assert_eq!(coverage_text(&list, Some(&list.coverage(log())), 30), expected);
}

#[test]
fn shows_the_lists() {
    let [first, second, ..] = Purpose::Gambling.lists() else { panic!("it has several") };
    let ads = "https://example.com/ads.txt";
    let known = [("Mine", true), (first.address, true), (ads, true), ("https://example.com/off.txt", false)];
    let known = known.map(|(source, is_in_use)| (source.parse::<ListSource>().unwrap(), is_in_use));
    let status = [
        "Mine | 1 | - | - | - | - | -",
        "Gambling | 9000 | - | - | - | - | -",
        &format!("{} | 9005 | 2026-12-22 14:03:11 | 2026-12-20 | 120 15 | - | -", first.address),
        &format!("{ads} | 0 | - | - | - | waits | offline"),
    ];
    let status = status.map(|line| line.replace(" | ", "\t").parse::<BlocklistStatus>().unwrap());
    let text = blocklists_text(&known, &["Mine".parse().unwrap(), "Old".parse().unwrap()], &status);
    let state = "9005 entries, changed 2026-12-20 (120 added, 15 removed), checked 2026-12-22 14:03:11";
    let expected = format!(
        "\n  Phishing and scams\n    {}  {}\n",
        Purpose::Scams.lists()[0].name,
        Purpose::Scams.lists()[0].address
    );
    assert!(text.contains(&expected), "{text}");
    let expected = format!(
        "\n* Gambling: 9000 entries, without 5 duplicates\n  * {}  {}: {state}\n    {}  {}\n",
        first.name, first.address, second.name, second.address
    );
    assert!(text.contains(&expected), "{text}");
    let expected = format!(
        "\n* Mine: 1 entry\n* {ads}: 0 entries, never checked (offline)\n  https://example.com/off.txt\n  Old\n"
    );
    assert!(text.ends_with(&expected), "{text}");
}
