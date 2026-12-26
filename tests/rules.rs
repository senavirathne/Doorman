use doorman::{Action, App, Connection, End, Kind, Rule, Rules, Subject};

fn rules(text: &str) -> Rules {
    text.parse().unwrap()
}

fn curl_to(host: &str) -> Connection {
    Connection {
        app: "/usr/bin/curl".parse().unwrap(),
        host: Some(host.parse().unwrap()),
        address: "93.184.216.34:443".parse().unwrap(),
        is_call: false,
    }
}

#[test]
fn no_matching_rule_means_no_decision() {
    assert_eq!(rules("allow /usr/bin/ssh *\n").decide(&curl_to("example.com")), None);
}

#[test]
fn the_most_specific_destination_wins_in_any_order() {
    let connection = curl_to("ads.example.com");
    for text in [
        "allow /usr/bin/curl *\nblock * *.example.com\n",
        "block * *.example.com\nallow /usr/bin/curl *\n",
        "allow * *.com\nblock * *.example.com\n",
        "allow * *.example.com\nblock * ads.example.com\n",
        "allow * ads.example.com\nblock * ads.example.com:443\n",
    ] {
        assert_eq!(rules(text).decide(&connection), Some(Action::Block), "{text}");
    }
}

#[test]
fn a_pattern_is_more_specific_than_its_domain() {
    let rules = rules("allow * video*.example.com\nblock * *.example.com\nblock * video-ads.example.com\n");
    assert_eq!(rules.decide(&curl_to("video-1.example.com")), Some(Action::Allow));
    assert_eq!(rules.decide(&curl_to("www.example.com")), Some(Action::Block));
    assert_eq!(rules.decide(&curl_to("video-ads.example.com")), Some(Action::Block));
}

#[test]
fn a_site_is_less_specific_than_its_hosts() {
    let rules = rules("allow * *\nblock /usr/bin/curl site:facebook.com\nallow * *.fbcdn.net\n");
    assert_eq!(rules.decide(&curl_to("www.facebook.com")), Some(Action::Block));
    assert_eq!(rules.decide(&curl_to("static.xx.fbcdn.net")), Some(Action::Allow));
    assert_eq!(rules.decide(&curl_to("example.com")), Some(Action::Allow));
}

#[test]
fn then_the_most_specific_app_wins() {
    let connection = curl_to("example.com");
    assert_eq!(rules("block * *\nallow /usr/bin/curl *\n").decide(&connection), Some(Action::Allow));
    assert_eq!(rules("block /usr *\nallow /usr/bin/curl *\n").decide(&connection), Some(Action::Allow));
    assert_eq!(
        rules("block * example.com\nallow /usr/bin/curl example.com\n").decide(&connection),
        Some(Action::Allow)
    );
}

#[test]
fn block_wins_a_tie() {
    let connection = curl_to("example.com");
    assert_eq!(rules("block * *\nallow * *\n").decide(&connection), Some(Action::Block));
    assert_eq!(rules("allow * *\nblock * *\n").decide(&connection), Some(Action::Block));
}

/// As when someone adds it again. Otherwise the older ones would stay, although nobody sees which one counts.
#[test]
fn the_last_of_several_limits_for_the_same_place_counts() {
    let text = "allow * *\n\
        slow * site:facebook.com to 2 Mbit/s\n\
        limit site:facebook.com 1 GB a day from 2026-12-24 09:00\n\
        pause * site:facebook.com above 5 Mbit/s over 30 s for 1 h\n\
        limit 5 GB a month\n\
        slow streaming to 1.1 Mbit/s\n\
        slow /usr/bin/curl site:facebook.com to 3 Mbit/s\n";
    let again = "slow * site:facebook.com to 5 Mbit/s\n\
        limit site:facebook.com 500 MB a day from 2026-12-24 10:00\n\
        pause * site:facebook.com above 8 Mbit/s over 10 s for 2 h\n\
        limit 2 GB a month\n\
        slow streaming to 2.5 Mbit/s\n";
    let others = "allow * *\nslow /usr/bin/curl site:facebook.com to 3 Mbit/s\n";
    assert_eq!(rules(&format!("{text}{again}")).to_string(), format!("{others}{again}"));
}

#[test]
fn keeps_comments_and_blank_lines() {
    let text = "# macOS itself\nallow /System *\n\n# mine\nblock /usr/bin/curl *\n";
    assert_eq!(rules(text).to_string(), text);
}

#[test]
fn adding_a_rule_replaces_the_opposite_one() {
    let mut rules = rules("# mine\nblock /usr/bin/curl example.com\nblock /usr/bin/curl *\n");
    rules.add("allow /usr/bin/curl example.com".parse().unwrap());
    assert_eq!(rules.to_string(), "# mine\nblock /usr/bin/curl *\nallow /usr/bin/curl example.com\n");
}

#[test]
fn removes_the_rule_for_an_app_and_destination() {
    let mut rules = rules("block /usr/bin/curl example.com\nblock /usr/bin/curl *\n");
    let (app, any) = ("/usr/bin/curl".parse().unwrap(), "*".parse().unwrap());
    assert!(rules.remove(&app, &any));
    assert_eq!(rules.to_string(), "block /usr/bin/curl example.com\n");
    assert!(!rules.remove(&app, &any));
}

#[test]
fn a_blocklist_comes_after_rules_that_name_the_host() {
    let connection = curl_to("ads.example.com");
    for text in ["", "allow * *\n", "allow /usr/bin/curl *\n", "allow * *:443\n"] {
        assert_eq!(rules(text).decide_listed(&connection, Subject::Place), Action::Block, "{text}");
    }
    for text in ["allow * ads.example.com\n", "allow /usr/bin/curl *.example.com\n", "allow * 93.184.216.34\n"] {
        assert_eq!(rules(text).decide_listed(&connection, Subject::Place), Action::Allow, "{text}");
    }
}

/// Such as the entry `/usr/bin/curl *`.
#[test]
fn a_program_on_a_blocklist_comes_after_rules_that_name_the_program_or_the_host() {
    let decide = |text: &str| rules(text).decide_listed(&curl_to("example.com"), Subject::Program);
    assert_eq!(["", "allow * *\n", "allow * *:443\n"].map(decide), [Action::Block; 3]);
    let named = ["allow /usr/bin/curl *\n", "allow /usr/bin/* *\n", "allow * example.com\n"];
    assert_eq!(named.map(decide), [Action::Allow; 3]);
}

#[test]
fn says_which_connections_would_be_blocked_now() {
    let rules = rules("allow * *\nblock * *.ads.com\nallow * good.example.com\n");
    let connections = ["x.ads.com", "example.com", "good.example.com"].map(curl_to);
    assert_eq!(rules.block(&connections, &[]), [true, false, false], "without the firewall, only the rules count");
    assert_eq!(rules.block(&connections, &[None, Some(Subject::Place), Some(Subject::Place)]), [true, true, false]);
}

/// The one without an end applies again afterwards.
#[test]
fn a_rule_that_ends_comes_on_top() {
    let is_over = |now: &str| {
        let now = now.parse().unwrap();
        move |rule: &Rule| matches!(rule.until, Some(End::At(end)) if end <= now)
    };
    let text = "allow /usr/bin/curl *\nblock /usr/bin/curl * until 2026-12-22 18:00\n";
    let mut rules = rules("allow /usr/bin/curl *\n");
    rules.add("allow /usr/bin/curl * until 2026-12-22 17:00".parse().unwrap());
    rules.add("block /usr/bin/curl * until 2026-12-22 18:00".parse().unwrap());
    assert_eq!(rules.to_string(), text);
    assert_eq!(rules.decide(&curl_to("example.com")), Some(Action::Block));
    assert!(!rules.remove_where(is_over("2026-12-22 17:59:59")) && rules.to_string() == text);
    assert!(rules.remove_where(is_over("2026-12-22 18:00")));
    assert_eq!(rules.to_string(), "allow /usr/bin/curl *\n");
}

#[test]
fn a_rule_without_an_end_replaces_one_that_ends() {
    let mut rules = rules("block /usr/bin/curl * until 2026-12-22 18:00\n");
    rules.add("allow /usr/bin/curl *".parse().unwrap());
    assert_eq!(rules.to_string(), "allow /usr/bin/curl *\n");
}

#[test]
fn removes_exactly_one_rule() {
    let (always, today) = ("allow /usr/bin/curl *", "allow /usr/bin/curl * until 2026-12-22 18:00");
    let mut rules = rules(&format!("{always}\n{today}\n"));
    assert!(rules.remove_rule(&today.parse().unwrap()));
    assert_eq!(rules.to_string(), format!("{always}\n"));
    assert!(!rules.remove_rule(&"block /usr/bin/curl *".parse().unwrap()));
}

#[test]
fn names_the_line_with_the_mistake() {
    let error = "allow /System *\n\ndeny /usr/bin/curl *\n".parse::<Rules>().unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 3: expected \"allow|block <app> <destination>\", found \"deny /usr/bin/curl *\""
    );
    // Other lines have another form, and people can edit the file.
    for (line, example) in [
        ("use mon 9-17", "use mon-fri 09:00-17:00"),
        ("use network Home", "use network a4:91:b1:00:11:22 Home"),
        ("limit 1 GB", "limit 1 GB a day"),
        ("slow * a.com 1 Mbit/s", "slow * example.com to 1.1 Mbit/s"),
        ("pause * a.com", "pause * example.com above 5 Mbit/s over 30 s for 1 h"),
        ("proxy work a.com", "proxy work * example.com"),
    ] {
        let error = line.parse::<Rules>().unwrap_err().to_string();
        assert_eq!(error, format!("line 1: expected a line such as \"{example}\", found \"{line}\""));
        example.parse::<Rules>().unwrap();
    }
}

#[test]
fn the_kind_follows_the_rule_for_everything() {
    let block_curl = "block /usr/bin/curl *\nblock * example.com\nblock * *:80\n";
    assert_eq!(rules(block_curl).kind(), Kind::Ask);
    assert_eq!(rules(&format!("allow * *\n{block_curl}")).kind(), Kind::BlockList);
    assert_eq!(rules("block * *\nallow /usr/bin/curl *\n").kind(), Kind::AllowList);
    assert_eq!(rules("block * *\nallow * *\n").kind(), Kind::AllowList); // block wins a tie
}

#[test]
fn the_installed_rules_allow_everything() {
    let rules = rules(include_str!("../Resources/doorman.rules"));
    assert_eq!(rules.kind(), Kind::BlockList);
    assert_eq!(rules.decide(&curl_to("example.com")), Some(Action::Allow));
}

/// Someone who removes that rule wants to be asked, but not about each part of macOS.
#[test]
fn without_that_rule_they_ask_about_all_but_macos() {
    let mut rules = rules(include_str!("../Resources/doorman.rules"));
    assert!(rules.remove(&App::Any, &"*".parse().unwrap()));
    let app = |path: &str| Connection { app: path.parse().unwrap(), ..curl_to("example.com") };
    assert_eq!(rules.decide(&app("/usr/libexec/trustd")), Some(Action::Allow));
    assert_eq!(rules.decide(&app("/usr/bin/curl")), None);
}
