//! Whom each app has contacted, as the log tells it.

use doorman::{
    Advice, Connection, Contact, LoggedConnection, Ownership, Purpose, Relation, Role, Rules, Tallies, contacts_csv,
};

const WEATHER: &str = "/Applications/Weather.app/Contents/MacOS/Weather";
const HELPER: &str = "/Applications/Weather.app/Contents/Helpers/Helper.app/Contents/MacOS/Helper";

/// A connection on 22 December that sent 100 bytes and received 1000, or that a list has blocked.
fn line(time: &str, action: &str, app: &str, host: &str, port: u16) -> LoggedConnection {
    let (data, list) = if action == "allow" { ("100|1000", "-") } else { ("0|0", Purpose::Ads.lists()[0].address) };
    let line =
        format!("2026-12-22 {time}|1|{action}|{app}|-|{host}|192.0.2.7:{port}|-|{data}|unverified (unsigned)|{list}");
    line.replace('|', "\t").parse().unwrap()
}

fn contacts(log: &[LoggedConnection]) -> Vec<Contact> {
    let rules = "allow * *\nblock * www.google-analytics.com\n".parse::<Rules>().unwrap();
    let are_blocked = |connections: &[Connection]| rules.block(connections, &vec![None; connections.len()]);
    Tallies::of(log.to_vec()).contacts(&rules, are_blocked)
}

#[test]
fn a_contact_is_all_that_an_app_has_with_a_host() {
    let log = [
        line("09:10:00", "allow", HELPER, "api.example.com", 443),
        line("09:00:00", "allow", WEATHER, "api.example.com", 80),
        line("09:20:00", "block", WEATHER, "www.google-analytics.com", 443),
        line("09:30:00", "block", WEATHER, "www.google-analytics.com", 443),
        line("09:05:00", "allow", "/usr/bin/curl", "api.example.com", 443),
    ];
    let contacts = contacts(&log);
    let hosts: Vec<_> = contacts.iter().map(|contact| (contact.app.name(), contact.to.to_string())).collect();
    let expected =
        [("Weather", "www.google-analytics.com"), ("Weather", "api.example.com"), ("curl", "api.example.com")];
    assert_eq!(hosts, expected.map(|(app, host)| (app, host.to_string())), "the latest comes first");

    let [analytics, api, _] = &contacts[..] else { panic!("{contacts:?}") };
    assert_eq!((api.allowed, api.blocked, api.sent, api.received), (2, 0, 200, 2000));
    assert_eq!(
        (api.first.to_string(), api.latest.to_string()),
        ("2026-12-22 09:00:00".into(), "2026-12-22 09:10:00".into())
    );
    assert_eq!((api.block.as_ref(), api.role, api.ownership), (None, None, Ownership::Unknown));

    assert_eq!((analytics.allowed, analytics.blocked, analytics.sent), (0, 2, 0));
    assert!(analytics.is_blocked && !api.is_blocked);
    assert_eq!((analytics.role.unwrap().0, analytics.ownership), (Role::Statistics, Ownership::Other("Google")));
    let block = analytics.block.as_ref().unwrap();
    assert_eq!((block.advice, block.blocked.start.to_string()), (Advice::Fine, "2026-12-22 09:30:00".into()));
}

/// Such as a call, or an app that has looked the address up in its own way.
#[test]
fn an_address_without_a_name_is_a_contact_too() {
    let contacts =
        contacts(&[line("09:00:00", "allow", WEATHER, "-", 3478), line("09:01:00", "allow", WEATHER, "-", 443)]);
    let [contact] = &contacts[..] else { panic!("{contacts:?}") };
    assert_eq!((contact.to.to_string(), contact.allowed), ("192.0.2.7".to_string(), 2));
}

/// A call has a few servers, and the next one has others.
#[test]
fn all_calls_of_an_app_are_one_contact() {
    let call = |address: &str| {
        let line = format!("2026-12-22 09:00:00|0|block|{WEATHER}|-|-|{address}|-|0|0|-|-|call|-|0");
        line.replace('|', "\t").parse::<LoggedConnection>().unwrap()
    };
    let contacts = contacts(&[call("203.0.113.7:3478"), call("203.0.113.8:3478"), call("192.168.1.9:37145")]);
    let [contact] = &contacts[..] else { panic!("{contacts:?}") };
    assert_eq!(
        (contact.to.to_string(), contact.name(), contact.blocked),
        ("calls".into(), "Calls, games etc.".into(), 3)
    );
}

/// Most people care about those who collect data, and it doesn't matter whose host it is.
#[test]
fn says_what_a_host_is_to_the_app() {
    let of = |host: &str| {
        let line =
            format!("2026-12-22 09:00:00|1|allow|/Applications/Slack.app|-|{host}|192.0.2.7:443|-|1|1|{}|-", SLACK);
        contacts(&[line.replace('|', "\t").parse().unwrap()])[0].relation()
    };
    assert_eq!(of("www.google-analytics.com"), Relation::Collector);
    assert_eq!(of("telemetry.slack.com"), Relation::Collector, "also if it is the maker's");
    assert_eq!(of("ads.example.com"), Relation::Collector, "also if only the name says so");
    assert_eq!(of("wss-primary.slack.com"), Relation::Maker);
    assert_eq!(of("api.stripe.com"), Relation::Other);
    assert_eq!(
        (of("d1.cloudfront.net"), of("example.com"), of("-")),
        (Relation::Unknown, Relation::Unknown, Relation::Unknown)
    );
}

const SLACK: &str = "Slack Technologies, Inc. (BQR82RBBHL)";

/// For a spreadsheet or an AI.
#[test]
fn the_table_has_a_line_for_each_contact() {
    let log = [
        line("09:00:00", "allow", WEATHER, "api.example.com", 443),
        line("09:20:00", "block", WEATHER, "www.google-analytics.com", 443),
    ];
    let table = contacts_csv(&contacts(&log));
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(
        lines,
        [
            "app,signed by,host,company,relation,purpose,who says so,connections,sent bytes,received bytes,blocked,blocked by,advice,first,last",
            "/Applications/Weather.app,No signature · publisher unknown,www.google-analytics.com,Google,collects data,Statistics about how people use apps,public lists,0,0,0,1,\"The list Ads, trackers and malware (hBlock)\",fine,2026-12-22 09:20:00,2026-12-22 09:20:00",
            "/Applications/Weather.app,No signature · publisher unknown,api.example.com,,unknown,,,1,100,1000,0,,,2026-12-22 09:00:00,2026-12-22 09:00:00",
        ]
    );
}
