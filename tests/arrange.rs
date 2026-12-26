//! How the lines of a report are sorted, grouped and searched.

use doorman::{Countries, Exported, Filter, GroupBy, LoggedConnection, Order, group, groups_csv};

const EDGE: &str = "/Applications/Microsoft Edge.app/Contents/Frameworks/Edge Helper.app/Contents/MacOS/Edge Helper";

/// Each line has a time, a program, a host with its address, and the bytes sent and received. It took a second.
fn log() -> Vec<LoggedConnection> {
    let lines = [
        ("09:00", EDGE, "www.facebook.com", "142.0.0.1", 10, 500),
        ("09:10", EDGE, "static.xx.fbcdn.net", "142.0.0.2", 10, 9_000),
        ("09:20", "/usr/bin/curl", "example.com", "142.0.0.3", 100, 3_000),
        ("09:30", "/usr/bin/curl", "example.com", "142.0.0.3", 100, 1_000),
        ("09:40", EDGE, "example.com", "142.0.0.3", 1, 1),
        ("09:50", "/usr/bin/nc", "-", "192.168.8.1", 20, 20),
    ];
    let line = |(time, program, host, address, sent, received): (&str, &str, &str, &str, u64, u64)| {
        format!("2026-12-22 {time}:00|1|allow|{program}|-|{host}|{address}:443|-|{sent}|{received}|-|-|-|-|1")
            .replace('|', "\t")
            .parse()
            .unwrap()
    };
    lines.map(line).to_vec()
}

/// Everything from 142.0.0.0 to 142.255.255.255 is in the United States.
fn countries() -> Countries {
    Countries::from(&b"\0\0\0\x02\x8e\0\0\0US\x8f\0\0\0\0\0"[..])
}

fn places(filter: Filter) -> Vec<String> {
    let nowhere = Exported::new(std::env::temp_dir().join("doorman-no-exports"));
    let lines = filter.summarize(log(), &countries(), &nowhere, |_| Vec::new());
    lines.iter().map(|line| format!("{} {}", line.latest.program.name(), line.place)).collect()
}

#[test]
fn any_column_can_come_first() {
    let sorted = |order: &str| places(Filter { order: order.parse().unwrap(), ..Filter::default() });
    assert_eq!(places(Filter::default()), sorted("last"));
    assert_eq!(sorted("last")[..2], ["nc 192.168.8.1", "Microsoft Edge example.com"], "the latest first");
    assert_eq!(sorted("-last")[0], "Microsoft Edge www.facebook.com", "the other way round");
    assert_eq!(sorted("data")[..2], ["Microsoft Edge static.xx.fbcdn.net", "curl example.com"], "the most first");
    assert_eq!(sorted("times")[0], "curl example.com");
    assert_eq!(sorted("duration")[0], "curl example.com", "the longest first");
    assert_eq!(sorted("speed")[..2], ["Microsoft Edge static.xx.fbcdn.net", "curl example.com"]);
    assert_eq!(sorted("program")[0], "curl example.com", "from A to Z");
    assert_eq!(sorted("site")[..2], ["nc 192.168.8.1", "Microsoft Edge example.com"]);
    for wrong in ["", "size", "--data", "Data"] {
        assert!(wrong.parse::<Order>().is_err(), "{wrong:?}");
    }
}

/// A table of its own: 142.0.0.0 to 142.0.0.1 is in the United States, and the rest in Sri Lanka.
#[test]
fn the_country_is_a_column_too() {
    let countries = Countries::from(&b"\0\0\0\x03\x8e\0\0\0US\x8e\0\0\x02LK\x8f\0\0\0\0\0"[..]);
    let nowhere = Exported::new(std::env::temp_dir().join("doorman-no-exports"));
    let places = |filter: &Filter| -> Vec<String> {
        let lines = filter.summarize(log(), &countries, &nowhere, |_| Vec::new());
        lines.iter().map(|line| line.place.to_string()).collect()
    };
    let sorted = |order: &str| places(&Filter { order: order.parse().unwrap(), ..Filter::default() });
    let from_a_to_z = ["example.com", "example.com", "static.xx.fbcdn.net", "www.facebook.com", "192.168.8.1"];
    assert_eq!(sorted("country"), from_a_to_z, "Sri Lanka, the United States, and then what is in no country");
    assert_eq!(sorted("-country")[1], "www.facebook.com", "the other way round");

    let found = |pattern: &str| {
        places(&Filter { columns: vec![("country".parse().unwrap(), pattern.to_string())], ..Filter::default() })
    };
    assert_eq!(found("^Sri Lanka$").len(), 3);
    assert_eq!(found("!united").len(), 4, "this includes what is in no country");

    let filter = Filter { order: "country".parse().unwrap(), ..Filter::default() };
    let groups = |by: GroupBy| -> Vec<String> {
        let lines = filter.summarize(log(), &countries, &nowhere, |_| Vec::new());
        let groups = group(lines, by, &countries, &filter);
        groups
            .into_iter()
            .map(|group| format!("{}: {}", group.name, Vec::from_iter(group.countries).join(", ")))
            .collect()
    };
    let nowhere_name = "Local network or unknown";
    let by_country = ["Sri Lanka: Sri Lanka", "United States: United States", &format!("{nowhere_name}: ")];
    assert_eq!(groups(GroupBy::Country), by_country);
    assert_eq!(groups(GroupBy::App), ["Microsoft Edge: Sri Lanka, United States", "curl: Sri Lanka", "nc: "]);
}

#[test]
fn lines_can_be_in_groups() {
    let nowhere = Exported::new(std::env::temp_dir().join("doorman-no-exports"));
    let groups = |by: &str, order: &str| -> Vec<String> {
        let filter = Filter { order: order.parse().unwrap(), ..Filter::default() };
        let lines = filter.summarize(log(), &countries(), &nowhere, |_| Vec::new());
        let groups = group(lines, by.parse().unwrap(), &countries(), &filter);
        groups.iter().map(|group| format!("{}: {} {}", group.name, group.lines.len(), group.count)).collect()
    };
    assert_eq!(
        groups("app", "last"),
        ["nc: 1 1", "Microsoft Edge: 3 3", "curl: 1 2"],
        "the group with the latest first"
    );
    assert_eq!(groups("app", "times")[0], "Microsoft Edge: 3 3");
    assert_eq!(groups("site", "data"), ["Facebook: 2 2", "example.com: 2 3", "Without a name: 1 1"]);
    assert_eq!(groups("country", "program"), ["Local network or unknown: 1 1", "United States: 4 5"]);
    assert_eq!(groups("decision", "last"), ["Allowed: 5 6"]);
    assert!("color".parse::<GroupBy>().is_err());

    let filter = Filter { order: "data".parse().unwrap(), ..Filter::default() };
    let lines = filter.summarize(log(), &countries(), &nowhere, |_| Vec::new());
    let groups = group(lines, GroupBy::Site, &countries(), &filter);
    let table = groups_csv(&groups, GroupBy::Site);
    let expected = "\
site,connections,seconds open,sent bytes,received bytes,Mbit/s while downloading,max Mbit/s,last
Facebook,2,2,20,9500,0.04,,2026-12-22 09:10:00
example.com,3,3,201,4001,0.01,,2026-12-22 09:40:00
Without a name,1,1,20,20,0.00,,2026-12-22 09:50:00
";
    assert_eq!(table, expected);
}

/// A group for a day has only what happened on that day.
#[test]
fn each_day_can_be_a_group() {
    let line = |day: &str, action: &str, received: u64| -> LoggedConnection {
        format!("2026-12-{day} 09:00:00|1|{action}|/usr/bin/curl|-|example.com|142.0.0.3:443|-|0|{received}")
            .replace('|', "\t")
            .parse()
            .unwrap()
    };
    let log = [line("21", "allow", 500), line("22", "allow", 70), line("22", "allow", 5), line("22", "block", 0)];
    let nowhere = Exported::new(std::env::temp_dir().join("doorman-no-exports"));
    let groups = |by: GroupBy| -> Vec<(String, usize, u64, u64)> {
        let filter = Filter { by_day: by == GroupBy::Date, ..Filter::default() };
        let lines = filter.summarize(log.clone(), &countries(), &nowhere, |_| Vec::new());
        let groups = group(lines, by, &countries(), &filter);
        groups.into_iter().map(|group| (group.name, group.lines.len(), group.count, group.received)).collect()
    };
    let expected = [("22 December 2026", 2, 3, 75), ("21 December 2026", 1, 1, 500)];
    assert_eq!(groups(GroupBy::Date), expected.map(|(name, lines, count, bytes)| (name.into(), lines, count, bytes)));
    let expected = [("Allowed", 1, 3, 575), ("Blocked", 1, 1, 0)];
    let mut decisions = groups(GroupBy::Decision);
    decisions.sort();
    assert_eq!(decisions, expected.map(|(name, lines, count, bytes)| (name.into(), lines, count, bytes)));
}

/// A steady download can have the higher average.
#[test]
fn the_speed_is_the_highest_one_everywhere() {
    let line = |host: &str, received: u64, seconds: u64, most: u64| -> LoggedConnection {
        let start = "2026-12-22 09:00:00|9|allow|/usr/bin/curl|-";
        let line = format!("{start}|{host}|142.0.0.1:443|-|0|{received}|-|-|-|-|{seconds}|-|{most}");
        line.replace('|', "\t").parse().unwrap()
    };
    let log = [line("steady.example", 8_000_000, 4, 2_100_000), line("burst.example", 3_000_000, 3, 2_500_000)];
    let nowhere = Exported::new(std::env::temp_dir().join("doorman-no-exports"));
    let lines = |filter: &Filter| filter.summarize(log.clone(), &countries(), &nowhere, |_| Vec::new());

    let filter = Filter { order: "speed".parse().unwrap(), ..Filter::default() };
    let names: Vec<_> = lines(&filter).iter().map(|line| line.place.to_string()).collect();
    assert_eq!(names, ["burst.example", "steady.example"]);
    let groups = group(lines(&filter), GroupBy::Host, &countries(), &filter);
    assert_eq!(groups.iter().map(|group| &group.name).collect::<Vec<_>>(), ["burst.example", "steady.example"]);
    let table = groups_csv(&groups, GroupBy::Host);
    assert!(table.contains("\nburst.example,1,9,0,3000000,8.00,20.00,"), "{table}");
    let columns = [("speed".parse().unwrap(), "^20[.]0 Mbit/s$".to_string())].into_iter().collect();
    assert_eq!(lines(&Filter { columns, ..Filter::default() }).len(), 1);
}

/// It looks at what the column shows.
#[test]
fn a_regular_expression_can_be_about_one_column() {
    let with = |columns: &[(&str, &str)]| {
        let columns = columns.iter().map(|(column, pattern)| (column.parse().unwrap(), pattern.to_string())).collect();
        Filter { columns, ..Filter::default() }
    };
    let found = |columns: &[(&str, &str)]| places(with(columns));
    assert_eq!(found(&[("program", "^curl$")]), ["curl example.com"]);
    assert_eq!(found(&[("program", "example")]).len(), 0, "that is in another column");
    assert_eq!(found(&[("site", "example|192")]).len(), 3);
    assert_eq!(found(&[("program", "Edge"), ("site", "!facebook|fbcdn")]), ["Microsoft Edge example.com"]);
    assert_eq!(found(&[("site", "^United States$")]).len(), 0, "that has a column of its own");
    assert_eq!(found(&[("country", "^United States$")]).len(), 4);
    assert_eq!(found(&[("times", "^2$")]), ["curl example.com"]);
    assert_eq!(found(&[("duration", "^2 s$")]), ["curl example.com"]);
    assert_eq!(found(&[("data", "^9 KB$")]), ["Microsoft Edge static.xx.fbcdn.net"]);
    assert_eq!(found(&[("speed", "^0[.]07 Mbit/s$")]), ["Microsoft Edge static.xx.fbcdn.net"]);
    assert_eq!(found(&[("last", "^09:[45]")]), ["nc 192.168.8.1", "Microsoft Edge example.com"]);
    assert_eq!(found(&[("last", "^2026-12-22 09:00")]), ["Microsoft Edge www.facebook.com"]);
    assert_eq!((found(&[("last", "^22 Dec")]).len(), found(&[("last", "^21 Dec")]).len()), (5, 0));
    assert_eq!(found(&[("last", "^(22|23|0[0-5]):")]).len(), 0);
    assert_eq!(found(&[("site", "")]).len(), 5);
    assert!(found(&[("site", "ads(")]).is_empty());
    assert!(with(&[("site", "ads(")]).problem().unwrap().starts_with("“ads(” isn’t a regular expression"));
}

#[test]
fn a_search_can_be_a_regular_expression() {
    let found = |search: &str| places(Filter { search: search.into(), is_regex: true, ..Filter::default() });
    assert_eq!(found(r"^(www|static)\."), ["Microsoft Edge static.xx.fbcdn.net", "Microsoft Edge www.facebook.com"]);
    assert_eq!(found("^/usr/bin/(curl|nc)$").len(), 2);
    assert_eq!(found("FBCDN").len(), 1, "whatever the case");
    assert_eq!(found("Edge.*facebook"), ["Microsoft Edge www.facebook.com"], "a line as a whole counts, too");
    assert_eq!(found("^142[.]0[.]0[.][12]:443$").len(), 2, "so does the address");
    assert_eq!(found("!Edge|example"), ["nc 192.168.8.1"], "what doesn't match");
    assert_eq!(found("").len(), 5);
    assert_eq!((found("!").len(), found("!ads(").len()), (0, 0));
    assert!(found("ads(").is_empty(), "rather nothing than everything");
    let problem = Filter { search: "ads(".into(), is_regex: true, ..Filter::default() }.problem().unwrap();
    assert!(problem.starts_with("“ads(” isn’t a regular expression: "), "{problem}");
    assert_eq!(Filter { search: "ads(".into(), ..Filter::default() }.problem(), None, "as a text it is fine");
}
