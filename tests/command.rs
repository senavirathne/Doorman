use std::path::PathBuf;

use doorman::{Command, Options, Usage};

fn command(arguments: &[&str]) -> Command {
    Options::parse(arguments).unwrap().command
}

#[test]
fn reads_each_command() {
    assert_eq!(command(&["run"]), Command::Run);
    assert_eq!(command(&["rules"]), Command::Rules);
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
        &["--rules"],
        &["--rules", "/tmp/r"],
    ] {
        assert_eq!(Options::parse(arguments), Err(Usage), "{arguments:?}");
    }
}

#[test]
fn usage_shows_every_command() {
    let usage = Usage.to_string();
    for command in ["run", "rules", "allow", "block", "remove"] {
        assert!(usage.contains(&format!("doorman {command}")), "{command}");
    }
}
