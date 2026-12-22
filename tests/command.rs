use std::path::PathBuf;

use doorman::{Command, End, Kind, Moment, Options, Usage};

fn command(arguments: &[&str]) -> Command {
    Options::parse(arguments).unwrap().command
}

#[test]
fn reads_each_command() {
    assert_eq!(command(&["run"]), Command::Run);
    assert_eq!(command(&["rules"]), Command::Rules);
    assert_eq!(command(&["data"]), Command::Data);
    assert_eq!((command(&["log"]), command(&["log", "7"])), (Command::Log(1), Command::Log(7)));
    assert_eq!(
        command(&["allow", "/usr/bin/curl", "example.com:443"]),
        Command::Add("allow /usr/bin/curl example.com:443".parse().unwrap())
    );
    assert_eq!(command(&["block", "/usr/bin/curl"]), Command::Add("block /usr/bin/curl *".parse().unwrap()));
}

#[test]
fn removes_what_the_same_words_added() {
    let any = Command::Remove("/usr/bin/curl".parse().unwrap(), "*".parse().unwrap());
    assert_eq!(command(&["remove", "/usr/bin/curl"]), any);
    let example = Command::Remove("/usr/bin/curl".parse().unwrap(), "example.com".parse().unwrap());
    assert_eq!(command(&["remove", "/usr/bin/curl", "example.com"]), example);
}

#[test]
fn a_rule_can_end() {
    let rule = "allow /usr/bin/curl * until 2026-12-22 18:00";
    let words = ["allow", "/usr/bin/curl", "until", "2026-12-22", "18:00"];
    assert_eq!(command(&words), Command::Add(rule.parse().unwrap()));
    let Command::Add(rule) = command(&["block", "/usr/bin/curl", "*", "until", "18:00"]) else { panic!() };
    let (now, Some(End::At(until))) = (Moment::now(), rule.until) else { panic!() };
    assert!(
        until > now && until.hour == 18 && until.day <= now.in_an_hour().day.next(),
        "the next time it is that late"
    );
}

#[test]
fn a_rule_can_last_until_something_happens() {
    for end in ["quit", "restart"] {
        let rule = format!("allow /usr/bin/curl * until {end}").parse().unwrap();
        assert_eq!(command(&["allow", "/usr/bin/curl", "until", end]), Command::Add(rule));
    }
}

#[test]
fn removes_a_line_that_the_rules_show() {
    let rule = "allow /usr/bin/curl * until 2026-12-22 18:00";
    let words: Vec<&str> = ["remove"].into_iter().chain(rule.split(' ')).collect();
    assert_eq!(command(&words), Command::RemoveRule(rule.parse().unwrap()));
}

#[test]
fn reads_the_commands_for_profiles() {
    let travel = || "Travel light".parse().unwrap();
    assert_eq!(command(&["profiles"]), Command::Profiles);
    assert_eq!(command(&["profile", "Travel light"]), Command::UseProfile(travel()));
    assert_eq!(command(&["add-profile", "Travel light", "allow-list"]), Command::AddProfile(travel(), Kind::AllowList));
    assert_eq!(command(&["remove-profile", "Travel light"]), Command::RemoveProfile(travel()));
    let weekdays = Some("mon-fri 09:00-17:00".parse().unwrap());
    assert_eq!(command(&["schedule", "Travel light", "mon-fri", "9:00-17:00"]), Command::Schedule(travel(), weekdays));
    assert_eq!(command(&["schedule", "Travel light", "never"]), Command::Schedule(travel(), None));
    let limit = Some("1.5 GB a month".parse().unwrap());
    assert_eq!(command(&["limit", "Travel light", "1.5", "GB", "a", "month"]), Command::Limit(travel(), limit));
    assert_eq!(command(&["limit", "Travel light", "none"]), Command::Limit(travel(), None));
    let hotel = || "Hotel Zur Post".to_string();
    assert_eq!(
        command(&["add-network", "Travel light", "Hotel Zur Post"]),
        Command::AddNetwork(travel(), hotel(), None)
    );
    let router = "a4:91:b1:00:11:22";
    assert_eq!(
        command(&["add-network", "Travel light", "Hotel Zur Post", router]),
        Command::AddNetwork(travel(), hotel(), Some(router.parse().unwrap()))
    );
    assert_eq!(
        command(&["remove-network", "Travel light", "Hotel Zur Post"]),
        Command::RemoveNetwork(travel(), hotel())
    );
}

#[test]
fn reads_the_command_for_speed_limits() {
    let limits = |hosts: &[&str]| {
        let limit = |host: &&str| format!("* {host} to 1.1 Mbit/s").parse().unwrap();
        Command::Slow(hosts.iter().map(limit).collect())
    };
    assert_eq!(command(&["slow", "*", "*.a.com", "to", "1.1", "Mbit/s"]), limits(&["*.a.com"]));
    assert_eq!(command(&["slow", "*", "*.a.com", "b.com", "to", "1.1", "Mbit/s"]), limits(&["*.a.com", "b.com"]));
    let full_speed = Command::FullSpeed("*".parse().unwrap(), "*.a.com".parse().unwrap());
    assert_eq!(command(&["slow", "*", "*.a.com", "never"]), full_speed);
}

#[test]
fn reads_the_commands_for_blocklists() {
    let address = "https://example.com/ads.txt";
    assert_eq!(command(&["blocklists"]), Command::Blocklists);
    assert_eq!(command(&["add-blocklist", address]), Command::AddBlocklist(address.parse().unwrap()));
    assert_eq!(command(&["remove-blocklist", address]), Command::RemoveBlocklist(address.parse().unwrap()));
    assert_eq!(command(&["add-blocklist", "My ads"]), Command::AddBlocklist("My ads".parse().unwrap()));
    let name = "My ads".parse().unwrap();
    assert_eq!(command(&["import-blocklist", "My ads", "a.txt"]), Command::ImportBlocklist(name, "a.txt".into()));
    assert_eq!(command(&["delete-blocklist", "My ads"]), Command::DeleteBlocklist("My ads".parse().unwrap()));
}

#[test]
fn takes_another_rules_file() {
    assert_eq!(Options::parse(["rules"]).unwrap().rules, PathBuf::from("/etc/doorman.rules"));
    assert_eq!(Options::parse(["--rules", "/tmp/r", "run"]).unwrap().rules, PathBuf::from("/tmp/r"));
}

#[test]
fn rejects_wrong_arguments() {
    for arguments in [
        &[][..],
        &["start"],
        &["run", "now"],
        &["allow"],
        &["allow", "curl"],
        &["allow", "/usr/bin/curl", "http://example.com"],
        &["allow", "/usr/bin/curl", "*", "more"],
        &["allow", "/usr/bin/curl", "until"],
        &["allow", "/usr/bin/curl", "until", "soon"],
        &["allow", "*", "until", "quit"],
        &["remove", "/usr/bin/curl", "until", "18:00"],
        &["profile"],
        &["profile", "a/b"],
        &["log", "week"],
        &["schedule", "Travel"],
        &["add-blocklist", "http://example.com/ads.txt"],
        &["import-blocklist", "ads.txt"],
        &["import-blocklist", "a/b", "ads.txt"],
        &["slow", "*", "*.example.com"],
        &["slow", "*", "to", "1.1", "Mbit/s"],
        &["slow", "*", "*.example.com", "to", "1.1"],
        &["slow", "*.example.com", "to", "1.1", "Mbit/s"],
        &["limit", "Travel"],
        &["limit", "Travel", "1.5", "GB"],
        &["add-network", "Travel"],
        &["add-network", "Travel", "Hotel", "192.168.1.1"],
        &["schedule", "Travel", "now"],
        &["add-profile", "Travel"],
        &["add-profile", "Travel", "allow"],
        &["--rules"],
        &["--rules", "/tmp/r"],
    ] {
        assert_eq!(Options::parse(arguments), Err(Usage), "{arguments:?}");
    }
}

#[test]
fn usage_shows_every_command() {
    let usage = Usage.to_string();
    let commands = [
        "run",
        "rules",
        "allow",
        "block",
        "remove",
        "profiles",
        "profile",
        "add-profile",
        "remove-profile",
        "data",
        "log",
        "schedule",
    ];
    for command in commands {
        assert!(usage.contains(&format!("doorman {command}")), "{command}");
    }
}
