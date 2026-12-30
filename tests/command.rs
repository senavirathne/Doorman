use std::path::PathBuf;

use doorman::{
    Action, App, AppPath, Choice, Column, Command, Day, Days, Destination, End, Filter, GroupBy, HELP, Host, KeepLog,
    Kind, LogForm, LogRequest, Moment, Options, PC, Part, Prompt, ProxyName, ProxyPlace, ProxyRule, Reset, SHORT_HELP,
    Setting, SiteName, SpeedUnit, Step, Undo, Way, command_line, for_windows, rules_path,
};

fn command(arguments: &[&str]) -> Command {
    Options::parse(arguments).unwrap().step.command
}

/// What Doorman says about wrong arguments.
fn mistake(arguments: &[&str]) -> String {
    match Options::parse(arguments) {
        Ok(options) => panic!("{arguments:?} is {options:?}"),
        Err(mistake) => mistake.to_string(),
    }
}

#[test]
fn reads_each_command() {
    assert_eq!(command(&["run"]), Command::Run);
    assert_eq!(command(&["rules"]), Command::Rules);
    assert_eq!(command(&["status"]), Command::Status);
    assert_eq!((command(&["data"]), command(&["data", "30"])), (Command::Data, Command::DataOfDays(30)));
    assert_eq!(command(&["data", "hosts"]), Command::DataOfHosts);
    assert_eq!(command(&["update-blocklists"]), Command::UpdateBlocklists);
    assert_eq!(command(&["new-session"]), Command::NewSession);
    assert_eq!(command(&["prompts"]), Command::Prompts);
    let [prompt, ..] = Prompt::ALL;
    assert_eq!(command(&["prompt", prompt.name]), Command::Prompt { prompt, with_data: false });
    assert_eq!(command(&["prompt", prompt.name, "--with-data"]), Command::Prompt { prompt, with_data: true });
    assert!(mistake(&["prompt", "all"]).starts_with("“all” isn’t one of these: blocked, unusual, "));
    let mail = "/Applications/Mail.app".parse::<AppPath>().unwrap();
    assert_eq!(command(&["privacy"]), Command::Privacy(None));
    assert_eq!(command(&["privacy", "/Applications/Mail.app"]), Command::Privacy(Some(mail)));
    assert_eq!(command(&["warnings"]), Command::Warnings);
    let mail = "/Applications/Mail.app".parse::<AppPath>().unwrap();
    assert_eq!(command(&["dismiss", "/Applications/Mail.app"]), Command::Dismiss(mail.clone(), None));
    let dismiss = Command::Dismiss(mail, Some("example.com".parse().unwrap()));
    assert_eq!(command(&["dismiss", "/Applications/Mail.app", "example.com"]), dismiss);
    let explain = Command::Explain("/Applications/Mail.app".parse().unwrap(), "example.com".parse().unwrap());
    assert_eq!(command(&["explain", "/Applications/Mail.app", "example.com"]), explain);
    assert!(!command(&["new-session"]).is_change(), "it changes no rule and no limit");
    let (site, host) = (|name: &str| name.parse::<SiteName>().unwrap(), "*.example.com".parse::<Host>().unwrap());
    let app = || "/Applications/WhatsApp.app".parse().unwrap();
    assert_eq!((command(&["ai-apps"]), command(&["ai-changes"])), (Command::AiApps, Command::AiChanges));
    assert_eq!(command(&["add-ai-app", "/Applications/WhatsApp.app"]), Command::AddAiApp(app()));
    assert_eq!(command(&["remove-ai-app", "/Applications/WhatsApp.app"]), Command::RemoveAiApp(app()));
    assert_eq!(command(&["undo"]), Command::Undo(Undo::Latest));
    assert_eq!(command(&["undo", "all"]), Command::Undo(Undo::All));
    let line = "block /Applications/WhatsApp.app *".parse().unwrap();
    assert_eq!(command(&["undo", "block", "/Applications/WhatsApp.app", "*"]), Command::Undo(Undo::Line(line)));
    assert_eq!(command(&["streaming-sites"]), Command::StreamingSites);
    assert_eq!(command(&["add-streaming-site", "Prime Video"]), Command::AddStreamingSite(site("Prime Video"), None));
    let added = Command::AddStreamingSite(site("My TV"), Some(host.clone()));
    assert_eq!(command(&["add-streaming-site", "My TV", "https://example.com/watch"]), added);
    let removed = Command::RemoveStreamingSite(site("My TV"), Some(host.clone()));
    assert_eq!(command(&["remove-streaming-site", "My TV", "example.com"]), removed);
    assert_eq!(
        command(&["delete-streaming-site", "My TV", "example.com"]),
        Command::DeleteStreamingSite(site("My TV"), host)
    );
    assert_eq!(command(&["reset-streaming-sites"]), Command::ResetStreamingSites);
    let speed = "1.1 Mbit/s".parse().unwrap();
    assert_eq!(command(&["slow", "streaming", "to", "1.1", "Mbit/s"]), Command::SlowStreaming(Some(speed)));
    assert_eq!(command(&["slow", "streaming", "never"]), Command::SlowStreaming(None));
    for help in [&[][..], &["help"], &["--help"], &["-h"]] {
        assert_eq!(command(help), Command::Help);
    }
    assert_eq!(
        command(&["allow", "/usr/bin/curl", "example.com:443"]),
        Command::Add("allow /usr/bin/curl example.com:443".parse().unwrap())
    );
    assert_eq!(command(&["block", "/usr/bin/curl"]), Command::Add("block /usr/bin/curl *".parse().unwrap()));
}

#[test]
fn reads_the_filters_of_the_log() {
    let log = |days, filter| Command::Log(LogRequest { days: Days::Last(days), filter, form: LogForm::Table });
    assert_eq!(command(&["log"]), log(1, Filter::default()));
    assert_eq!(command(&["log", "7"]), log(7, Filter::default()));
    let days = |words: &[&str]| match command(&[&["log"], words].concat()) {
        Command::Log(LogRequest { days, .. }) => days,
        other => panic!("{other:?}"),
    };
    let day = |text: &str| text.parse::<Day>().unwrap();
    assert_eq!(days(&["2026-12-01"]), Days::Between(day("2026-12-01"), day("2026-12-01")));
    let first_days = Days::Between(day("2026-12-01"), day("2026-12-10"));
    assert_eq!(days(&["2026-12-01", "to", "2026-12-10", "--no-browsers"]), first_days);
    assert_eq!(days(&["2026-12-10", "to", "2026-12-01"]), first_days, "in either order");
    for wrong in
        [&["log", "0"][..], &["log", "2026-13-01"], &["log", "2026-12-01", "to"], &["log", "2026-12-01", "to", "x"]]
    {
        assert!(mistake(wrong).contains("isn’t a number of days, a day such as 2026-12-24"), "{}", mistake(wrong));
    }
    let search = Filter { search: "google".into(), country: Some("LK".parse().unwrap()), ..Filter::default() };
    assert_eq!(command(&["log", "--search", "google", "7", "--country", "LK"]), log(7, search));
    let filter = Filter {
        without_browsers: true,
        only: Some(Action::Allow),
        without_exported: true,
        by_domain: true,
        ..Filter::default()
    };
    let words = ["log", "30", "--no-browsers", "--no-blocked", "--new", "--by-domain"];
    assert_eq!(command(&words), log(30, filter));
    for (word, form) in [("--for-ai", LogForm::ForAi), ("--by-country", LogForm::ByCountry)] {
        assert_eq!(
            command(&["log", word]),
            Command::Log(LogRequest { days: Days::Last(1), filter: Filter::default(), form })
        );
    }
    let filter =
        Filter { search: "^ads?".into(), is_regex: true, order: "-data".parse().unwrap(), ..Filter::default() };
    assert_eq!(command(&["log", "--regex", "^ads?", "--sort", "-data"]), log(1, filter));
    let columns = vec![(Column::Program, "Edge".to_string()), (Column::Site, "^static".to_string())];
    let words = ["log", "--regex-in", "program", "Edge", "--regex-in", "site", "^static"];
    assert_eq!(command(&words), log(1, Filter { columns, ..Filter::default() }));
    let names_only = Filter { without_addresses: true, ..Filter::default() };
    assert_eq!(command(&["log", "--no-addresses"]), log(1, names_only));
    for other in [&["--group-by", "host"][..], &["--by-country"]] {
        let problem = mistake(&[&["log", "--no-addresses"], other].concat());
        assert!(problem.contains("--no-addresses is only for the list of connections and --for-ai."), "{problem}");
    }
    let form = LogForm::Groups(GroupBy::Site);
    let by_site = LogRequest { days: Days::Last(7), filter: Filter::default(), form };
    assert_eq!(command(&["log", "7", "--group-by", "site"]), Command::Log(by_site));
    let only_blocked = Filter { only: Some(Action::Block), ..Filter::default() };
    assert_eq!(command(&["log", "--only-blocked"]), log(1, only_blocked));
    let filter = Filter { by_day: true, ..Filter::default() };
    let by_date = LogRequest { days: Days::Last(7), filter, form: LogForm::Groups(GroupBy::Date) };
    assert_eq!(command(&["log", "7", "--group-by", "date"]), Command::Log(by_date));
    let filter = Filter { faster_than: Some("5 Mbit/s".parse().unwrap()), ..Filter::default() };
    for speed in [&["5", "Mbit/s"][..], &["5"], &["5 Mbit/s"]] {
        let words = [&["log", "--faster-than"], speed, &["7"]].concat();
        assert_eq!(command(&words), log(7, filter.clone()), "{words:?}");
    }
}

#[test]
fn the_log_has_either_what_is_blocked_or_the_rest() {
    let [only, no] = ["--only-blocked", "--no-blocked"];
    for words in [["log", only, no], ["log", no, only]] {
        let expected = "--only-blocked and --no-blocked are opposites, so use only one of them.\n";
        assert!(mistake(&words).starts_with(expected), "{words:?}: {}", mistake(&words));
    }
    assert_eq!(command(&["log", only, only]), command(&["log", only]));
}

/// Otherwise the log would just look empty.
#[test]
fn the_log_has_only_days_that_exist() {
    for (day, last) in [
        ("2026-02-30", "2026-02-28"),
        ("2026-02-29", "2026-02-28"),
        ("2028-02-30", "2028-02-29"),
        ("2100-02-29", "2100-02-28"),
        ("2026-04-31", "2026-04-30"),
    ] {
        let expected = format!("There is no day {day}. That month ends on {last}.\n");
        for words in [&["log", day][..], &["log", "2026-01-01", "to", day], &["log", day, "to", "2126-01-01"]] {
            assert!(mistake(words).starts_with(&expected), "{words:?}: {}", mistake(words));
        }
    }
    for day in ["2028-02-29", "2000-02-29", "2026-02-28", "2026-01-31", "2026-12-31", "65535-12-31"] {
        command(&["log", day]);
    }
}

/// `10:00-10:00` could be a whole day or nothing.
#[test]
fn a_scheduled_time_does_not_end_when_it_begins() {
    let ambiguous = "It begins and ends at the same time. For a whole day, write 00:00-24:00.";
    for times in
        ["sat 10:00-10:00", "mon-fri 9:00-09:00", "2126-12-24 10:00-10:00", "sat 24:00-24:00", "sat 24:00-0:00"]
    {
        let words = [&["schedule", "Work"], &times.split(' ').collect::<Vec<_>>()[..]].concat();
        for words in [words, vec!["schedule", "off", times]] {
            assert!(mistake(&words).starts_with(ambiguous), "{words:?}: {}", mistake(&words));
        }
        let removal = [&["unschedule", "Work"], &times.split(' ').collect::<Vec<_>>()[..]].concat();
        assert!(matches!(command(&removal), Command::RemoveSchedule(_, Some(_))), "older versions had such times");
    }
    let whole_day = command(&["schedule", "Work", "sat", "00:00-24:00"]);
    assert_eq!(command(&["schedule", "Work", "sat", "0:00-00:00"]), whole_day);
    let removal = command(&["unschedule", "Work", "sat", "00:00-24:00"]);
    assert_eq!(command(&["unschedule", "Work", "sat", "00:00-00:00"]), removal);
    command(&["schedule", "Work", "2126-12-24", "10:00", "to", "2126-12-25", "10:00"]);
}

/// As people copy it from their browser. Doorman says which part it uses, because it can't tell pages apart.
#[test]
fn a_web_address_stands_for_its_host() {
    for (text, place) in [
        ("https://www.example.org/page", "www.example.org"),
        ("HTTPS://Example.ORG", "example.org"),
        ("www.example.org/page?a=https://b.example/#c", "www.example.org"),
        ("http://example.org:8080?a=b", "example.org:8080"),
        ("https://anna:secret@example.org/", "example.org"),
        ("https://203.0.113.7/24", "203.0.113.7"),
        ("203.0.113.7/admin", "203.0.113.7"),
        ("http://[2001:db8::1]/a", "2001:db8::1"),
        ("http://[2001:db8::1]:8080/a", "[2001:db8::1]:8080"),
    ] {
        let note = format!("This is for {place}, the host in the web address.");
        for (words, same) in [
            (&["block", "/usr/bin/curl"][..], &[][..]),
            (&["remove", "/usr/bin/curl"], &[]),
            (&["remove", "block", "/usr/bin/curl"], &[]),
            (&["slow", "*"], &["to", "1", "Mbit/s"]),
            (&["slow", "*"], &["never"]),
            (&["pause", "*"], &["above", "5", "Mbit/s", "for", "1", "h"]),
            (&["pause", "*"], &["never"]),
            (&["explain", "/usr/bin/curl"], &[]),
            (&["dismiss", "/usr/bin/curl"], &[]),
        ] {
            let read = |place: &str| Options::parse([words, &[place], same].concat()).unwrap();
            assert_eq!(read(text).step, read(place).step, "{words:?} {text}");
            assert_eq!((read(text).notes, read(place).notes), (vec![note.clone()], Vec::<String>::new()), "{text}");
        }
    }
    let steps = ["do", "block /usr/bin/curl https://a.org/x", "slow '*' b.org https://c.org/x to 1 Mbit/s"];
    let notes = ["a.org", "c.org"].map(|host| format!("This is for {host}, the host in the web address."));
    assert_eq!(Options::parse(steps).unwrap().notes, notes);
    for wrong in ["https://", "https:///a", "10.0.0.0/33", "example.com/24", "a b/c", "https://example..com/"] {
        assert!(mistake(&["block", "/usr/bin/curl", wrong]).contains("isn’t a destination such as"), "{wrong}");
    }
    assert!(mistake(&["slow", "*", "https://nas/a", "to", "1", "Mbit/s"]).contains("isn’t an address such as"));
}

/// Doorman sees names as the network has them.
#[test]
fn a_name_with_other_letters_needs_its_other_form() {
    for words in [
        &["block", "/usr/bin/curl", "münchen.de"][..],
        &["allow", "/usr/bin/curl", "https://www.münchen.de/a"],
        &["slow", "*", "münchen.de", "to", "1", "Mbit/s"],
        &["limit", "Default", "münchen.de", "1", "GB", "a", "day"],
        &["add-streaming-site", "TV", "münchen.de"],
    ] {
        let expected = "has other letters than a to z. Write its xn-- form, such as xn--mnchen-3ya.de for münchen.de.";
        assert!(mistake(words).contains(expected), "{words:?}: {}", mistake(words));
    }
    command(&["block", "/usr/bin/curl", "xn--mnchen-3ya.de"]);
    let app_without_path = mistake(&["limit", "Default", "Café", "1", "GB", "a", "day"]);
    assert!(app_without_path.contains("the full path of an app"), "{app_without_path}");
}

#[test]
fn removes_what_the_same_words_added() {
    let any = Command::Remove("/usr/bin/curl".parse().unwrap(), "*".parse().unwrap());
    assert_eq!(command(&["remove", "/usr/bin/curl"]), any);
    let example = Command::Remove("/usr/bin/curl".parse().unwrap(), "example.com".parse().unwrap());
    assert_eq!(command(&["remove", "/usr/bin/curl", "example.com"]), example);
}

#[test]
fn a_rule_can_be_about_calls() {
    let rule = "block /Applications/WhatsApp.app calls".parse().unwrap();
    assert_eq!(command(&["block", "/Applications/WhatsApp.app", "calls"]), Command::Add(rule));
    let removal = Command::Remove("/Applications/WhatsApp.app".parse().unwrap(), Destination::CALLS);
    assert_eq!(command(&["remove", "/Applications/WhatsApp.app", "calls"]), removal);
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

/// Also shortly after midnight.
#[test]
fn a_time_without_a_day_is_the_next_one() {
    let now = Moment::now();
    for time in ["00:00", "00:01", "23:59"] {
        let Command::Add(rule) = command(&["block", "/usr/bin/curl", "until", time]) else { panic!() };
        let Some(End::At(until)) = rule.until else { panic!() };
        assert!(until > now && until.day <= now.day.next().next(), "{time}: {until}");
    }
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
    assert_eq!((command(&["off"]), command(&["on"])), (Command::Off, Command::On));
    assert_eq!((command(&["quit"]), command(&["start"])), (Command::Quit, Command::Start));
    assert_eq!(command(&["uninstall"]), Command::Uninstall { everything: false });
    assert_eq!(command(&["uninstall", "everything"]), Command::Uninstall { everything: true });
    for (name, what, is_change) in [
        ("settings", Reset::Settings, false), // only how it looks for this user
        ("rules", Reset::Rules, true),
        ("history", Reset::History, true),
        ("everything", Reset::Everything, true),
    ] {
        let command = command(&["reset", name]);
        assert_eq!((command.is_change(), command), (is_change, Command::Reset(what)));
    }
    assert_eq!(command(&["export", "a b.txt"]), Command::Export("a b.txt".into()));
    assert_eq!(command(&["import", "a b.txt"]), Command::Import("a b.txt".into()));
    assert!(!command(&["export", "a.txt"]).is_change() && command(&["import", "a.txt"]).is_change());
    let choices = "“all” isn’t one of these: settings, rules, history, everything.\n";
    assert!(mistake(&["reset", "all"]).starts_with(choices), "{}", mistake(&["reset", "all"]));
    assert_eq!(command(&["add-profile", "Travel light", "allow-list"]), Command::AddProfile(travel(), Kind::AllowList));
    assert_eq!(command(&["remove-profile", "Travel light"]), Command::RemoveProfile(travel()));
    assert_eq!(command(&["kind", "Travel light", "ask"]), Command::ChangeKind(travel(), Kind::Ask));
    let times = || "mon-fri 09:00-17:00".parse().unwrap();
    assert_eq!(command(&["schedule"]), Command::Schedules);
    assert_eq!(
        command(&["schedule", "Travel light", "mon-fri", "9:00-17:00"]),
        Command::AddSchedule(Choice::Profile(travel()), times())
    );
    let removal = Command::RemoveSchedule(Choice::Profile(travel()), Some(times()));
    assert_eq!(command(&["unschedule", "Travel light", "mon-fri", "9:00-17:00"]), removal);
    let removal = Command::RemoveSchedule(Choice::Profile(travel()), None);
    assert_eq!(command(&["schedule", "Travel light", "never"]), removal);
    for off in ["off", "Off"] {
        let command = command(&["schedule", off, "mon-fri", "9:00-17:00"]);
        assert_eq!(command, Command::AddSchedule(Choice::Off, times()));
    }
    let date = "2026-12-24 18:00 to 2026-12-27 08:00".parse().unwrap();
    let journey = Command::AddSchedule(Choice::Profile(travel()), date);
    assert_eq!(command(&["schedule", "Travel light", "2026-12-24", "18:00", "to", "2026-12-27", "8:00"]), journey);
    for limit in ["1.5 GB a month", "1 GB for 24 h", "500 MB a day until 2027-01-05 12:00", "2 GB until midnight"] {
        let words = [&["limit", "Travel light"][..], &limit.split(' ').collect::<Vec<_>>()].concat();
        assert_eq!(command(&words), Command::Limit(travel(), Part::EVERYTHING, Some(limit.parse().unwrap())));
    }
    for (words, part) in [
        (&[][..], "*"),
        (&["YouTube"], "site:youtube.com"),
        (&["https://example.com/a"], "site:example.com"),
        (&["/Applications/Google Chrome.app"], "/Applications/Google Chrome.app *"),
        (&["/Applications/Google Chrome.app", "YouTube"], "/Applications/Google Chrome.app site:youtube.com"),
        (&["/Applications/Dropbox.app", "*"], "/Applications/Dropbox.app *"),
        (&["*", "youtube.com"], "site:youtube.com"),
        (&["*"], "*"),
    ] {
        let limit = |end: &[&str]| command(&[&["limit", "Travel light"], words, end].concat());
        let expected = |limit| Command::Limit(travel(), part.parse().unwrap(), limit);
        assert_eq!(limit(&["500", "MB", "a", "day"]), expected(Some("500 MB a day".parse().unwrap())), "{words:?}");
        assert_eq!(limit(&["none"]), expected(None), "{words:?}");
    }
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
    let full_speed = |hosts: &[&str]| {
        Command::FullSpeed("*".parse().unwrap(), hosts.iter().map(|host| host.parse().unwrap()).collect())
    };
    assert_eq!(command(&["slow", "*", "*.a.com", "never"]), full_speed(&["*.a.com"]));
    assert_eq!(command(&["slow", "*", "to", "1.1", "Mbit/s"]), limits(&["*"]), "all connections");
    assert_eq!(command(&["slow", "*", "never"]), full_speed(&["*"]));
    let instagram = ["*.cdninstagram.com", "instagram*.fbcdn.net"];
    assert_eq!(command(&["slow", "*", "Instagram", "to", "1.1", "Mbit/s"]), limits(&instagram));
    assert_eq!(command(&["slow", "*", "instagram", "never"]), full_speed(&instagram));
}

#[test]
fn reads_the_commands_for_proxies() {
    let work: ProxyName = "work".parse().unwrap();
    let (name, address) = (work.clone(), "socks5://me:secret@127.0.0.1:1080");
    assert_eq!(command(&["proxies"]), Command::Proxies);
    assert_eq!(command(&["proxy", "add", "work", address]), Command::AddProxy(name.clone(), address.parse().unwrap()));
    assert_eq!(command(&["proxy", "remove", "work"]), Command::RemoveProxy(name.clone()));
    assert_eq!(command(&["proxy", "test", "work"]), Command::TestProxy(name));
    let rule = |text: &str| text.parse::<ProxyRule>().unwrap();
    for (typed, expected) in [
        (&["proxy", "use", "work", "/Applications/My Chat.app"][..], &["work /Applications/My Chat.app *"][..]),
        (&["proxy", "use", "none", "*", "example.com:443"], &["none * example.com:443"]),
        (
            &["proxy", "use", "work", "*", "https://www.example.com/a", "youtube", "country:Germany", "a.b.example"],
            &["work * site:example.com", "work * site:youtube.com", "work * country:DE", "work * *.a.b.example"],
        ),
    ] {
        assert_eq!(command(typed), Command::UseProxy(expected.iter().map(|text| rule(text)).collect()), "{typed:?}");
    }
    let forget = Command::ForgetProxy("/usr/bin/curl".parse().unwrap(), vec![rule("work * country:DE").place]);
    assert_eq!(command(&["proxy", "forget", "/usr/bin/curl", "country:DE"]), forget);
    let everywhere = Command::ForgetProxy(App::Any, vec![ProxyPlace::EVERYWHERE]);
    assert_eq!(command(&["proxy", "forget", "*"]), everywhere);

    assert!(mistake(&["proxy", "add", "none", address]).contains("“none” isn’t a name for a proxy, such as work."));
    let wrong = mistake(&["proxy", "add", "work", "vmess://me:secret@example.com"]);
    assert!(wrong.contains("It starts with socks5://") && !wrong.contains("secret"), "{wrong}");
    assert!(mistake(&["proxy", "use", "work", "*", "country:Atlantis"]).contains("“country:Atlantis” isn’t"));
    assert!(mistake(&["proxy", "use", "work"]).contains("doorman proxy use <name>"));
}

#[test]
fn reads_the_command_that_blocks_large_downloads() {
    let words = |text: &str| command(&text.split(' ').collect::<Vec<_>>());
    let pauses = |hosts: &[&str], rest: &str| {
        Command::Pause(hosts.iter().map(|host| format!("/usr/bin/curl {host} {rest}").parse().unwrap()).collect())
    };
    let ten = "above 5 Mbit/s over 10 s for 30 min";
    assert_eq!(words(&format!("pause /usr/bin/curl *.a.com {ten}")), pauses(&["*.a.com"], ten));
    let five = "above 0.5 Mbit/s over 5 s for 2 h";
    assert_eq!(words("pause /usr/bin/curl * above 0.5 Mbit/s for 2 h"), pauses(&["*"], five));
    let instagram = ["*.cdninstagram.com", "instagram*.fbcdn.net"];
    assert_eq!(words(&format!("pause /usr/bin/curl Instagram {ten}")), pauses(&instagram, ten));
    let never = Command::Unpause("/usr/bin/curl".parse().unwrap(), vec!["*.a.com".parse().unwrap()]);
    assert_eq!(words("pause /usr/bin/curl *.a.com never"), never);
}

#[test]
fn reads_the_command_that_limits_the_log() {
    assert_eq!(command(&["keep-log"]), Command::LogLimit);
    assert_eq!(command(&["keep-log", "60", "days"]), Command::KeepLog(KeepLog::days(60)));
    assert_eq!(command(&["keep-log", "5", "years"]), Command::KeepLog(KeepLog::days(5 * 365)));
    assert_eq!(command(&["keep-log", "50", "GB"]), Command::KeepLog(KeepLog::Size(50_000_000_000)));
    assert_eq!(command(&["keep-log", "forever"]), Command::KeepLog(KeepLog::Forever));
    for wrong in ["0 days", "14", "0 MB", "100 MB a day", "long"] {
        let words = [&["keep-log"], &wrong.split(' ').collect::<Vec<_>>()[..]].concat();
        let expected = "isn’t a time such as 60 days, a size such as 2 GB, or the word forever";
        assert!(mistake(&words).contains(expected), "{wrong}: {}", mistake(&words));
    }
}

/// Someone sends it themselves, so it needs no approval.
#[test]
fn a_report_can_have_the_connections_of_an_app_and_a_way_out() {
    let (what, chat) = ("My chat can't connect", "/Applications/Chat.app");
    let report = |app: Option<&str>, to| {
        let app = app.map(|app| app.parse().unwrap());
        Command::Report { what: what.to_string(), app, to }
    };
    assert_eq!(command(&["report", what]), report(None, None));
    assert_eq!(command(&["report", what, "for", chat]), report(Some(chat), None));
    assert_eq!(command(&["report", what, "to", "github"]), report(None, Some(Way::GitHub)));
    for words in [["for", chat, "to", "mail"], ["to", "mail", "for", chat]] {
        let command = command(&[&["report", what][..], &words].concat());
        assert_eq!(command, report(Some(chat), Some(Way::Mail)));
        assert!(!command.is_change());
    }
    for wrong in [&["report"][..], &["report", " "], &["report", "my", "chat"], &["report", what, "for"]] {
        assert!(mistake(wrong).contains("doorman report"), "{wrong:?}");
    }
    assert!(mistake(&["report", what, "to", "me"]).contains("“me” isn’t"));
    assert!(mistake(&["report", what, "for", "Chat"]).contains("“Chat” isn’t"));
}

#[test]
fn reads_the_commands_about_doorman_itself() {
    assert_eq!(command(&["about"]), Command::About);
    for words in ["version", "--version", "-V"] {
        assert_eq!(command(&[words]), Command::Version);
    }
    assert!(!command(&["about"]).is_change() && !command(&["version"]).is_change());
}

#[test]
fn reads_the_commands_for_the_settings() {
    assert_eq!(command(&["settings"]), Command::Settings);
    assert_eq!(command(&["set", "speeds", "MB/s"]), Command::Set(Setting::Speeds(SpeedUnit::Bytes)));
    assert!(!command(&["set", "menu-data", "month"]).is_change(), "it needs no administrator");
    let limits = command(&["slow", "*", "*.a.com", "to", "0.5", "MB/s"]);
    assert_eq!(limits, Command::Slow(vec!["* *.a.com to 4 Mbit/s".parse().unwrap()]));
    let Command::Log(LogRequest { filter, .. }) = command(&["log", "--faster-than", "0.5", "MB/s", "7"]) else {
        panic!()
    };
    assert_eq!(filter.faster_than, Some("4 Mbit/s".parse().unwrap()));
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
    assert_eq!(command(&["show-blocklist", "My ads"]), Command::ShowBlocklist("My ads".parse().unwrap()));
    assert_eq!(command(&["check-blocklist", "a.txt"]), Command::CheckBlocklist("a.txt".into()));
    assert_eq!(command(&["blocklist-format"]), Command::BlocklistFormat);
    let entry = Command::RemoveFromBlocklist("My ads".parse().unwrap(), "*.ads.com".to_string());
    assert_eq!(command(&["remove-from-blocklist", "My ads", "*.ads.com"]), entry);
}

#[test]
fn takes_another_rules_file() {
    assert_eq!(Options::parse(["rules"]).unwrap().rules, rules_path());
    assert_eq!(Options::parse(["--rules", "/tmp/r", "run"]).unwrap().rules, PathBuf::from("/tmp/r"));
}

#[test]
fn rules_can_be_for_another_profile() {
    let travel = Some("Travel".parse().unwrap());
    let step = Options::parse(["--profile", "Travel", "block", "/usr/bin/curl"]).unwrap().step;
    assert_eq!((step.profile, &step.command), (travel.clone(), &command(&["block", "/usr/bin/curl"])));
    let step = Options::parse(["slow", "streaming", "never", "--profile", "Travel"]).unwrap().step;
    assert_eq!((step.profile, step.command), (travel.clone(), Command::SlowStreaming(None)));
    let step = Options::parse(["rules", "--uses", "--profile", "Travel"]).unwrap().step;
    assert_eq!((step.profile, step.command), (travel, Command::RuleUses));
}

#[test]
fn can_do_several_things() {
    let steps =
        ["add-profile \"Travel light\" allow-list", "sudo doorman allow /usr/bin/curl --profile 'Travel light'"];
    let expected = [
        Step { profile: None, command: command(&["add-profile", "Travel light", "allow-list"]) },
        Step { profile: Some("Travel light".parse().unwrap()), command: command(&["allow", "/usr/bin/curl"]) },
    ];
    assert_eq!(command(&["do", steps[0], steps[1]]), Command::Do(expected.to_vec()));
    assert!(mistake(&["do", steps[0], "profile a/b"]).starts_with("profile a/b: “a/b” isn’t"));
    assert!(mistake(&["do", "block \"/Applications"]).contains("quote"));
    for step in ["run", "do rules", "", "--rules /tmp/r rules", "--profile Travel status"] {
        mistake(&["do", step]);
    }
}

/// Whoever wrote the command, such as an AI, can correct it without looking anything up.
#[test]
fn says_what_is_wrong() {
    for (arguments, part) in [
        (&["begin"][..], "There is no command “begin”."),
        (&["allow", "curl"], "“curl” isn’t an app."),
        (&["allow", "/usr/bin/curl", "example,com"], "“example,com” isn’t a destination such as"),
        (&["allow", "/usr/bin/curl", "until", "soon"], "“soon” isn’t a time such as 18:00"),
        (&["add-profile", "Travel", "allow"], "“allow” isn’t a kind of profile: allow-list, block-list or ask."),
        (&["profile", "a/b"], "“a/b” isn’t a name for a profile."),
        (
            &["block", "*", "calls"],
            &format!("Whose calls? “*” stands for every app, and so for VPNs and the {PC}’s clock too."),
        ),
        (&["slow", "/opt/chat", "calls", "to", "1", "Mbit/s"], "Doorman can block calls, but not slow them down."),
        (&["slow", "/opt/chat", "calls", "never"], "Doorman can block calls, but not slow them down."),
        (
            &["pause", "/opt/chat", "calls", "above", "5", "Mbit/s", "for", "1", "h"],
            "Doorman can block calls, but not slow them down.",
        ),
        (&["limit", "Travel", "/opt/chat", "calls", "1", "GB", "a", "day"], "“calls” isn’t a site such as"),
        (
            &["slow", "*", "Nosite", "to", "1", "Mbit/s"],
            "“Nosite” isn’t an address such as example.com, or a streaming site such as YouTube.",
        ),
        (
            &["slow", "*", "YouTube", "WhatsApp", "to", "1", "Mbit/s"],
            "“WhatsApp” isn’t an address such as site:web.whatsapp.com, or a streaming site such as YouTube.",
        ),
        (&["pause", "*", "a.com", "above", "5", "for", "1", "h"], "“5” isn’t a speed such as 1.1 Mbit/s."),
        (&["pause", "*", "a.com", "above", "5", "Mbit/s", "for", "ever"], "“ever” isn’t a time such as 30 min or 2 h."),
        (&["set", "speeds", "fast"], "“fast” isn’t one of these: Mbit/s, MB/s."),
        (&["do", "set speeds MB/s"], "set speeds MB/s: This only works on its own."),
        (&["do", "import a.txt"], "import a.txt: This only works on its own."),
        (&["log", "week"], "“week” isn’t a number of days, a day such as 2026-12-24, or a filter such as --by-domain."),
        (&["schedule", "Travel", "now"], "“now” isn’t a time such as mon-fri 09:00-17:00, or 2026-12-24 18:00 to"),
        (&["limit", "Travel", "1.5", "GB"], "“1.5 GB” isn’t a limit such as 1 GB for 24 h or 500 MB a day."),
        (&["limit", "Travel", "a.com", "1.5", "GB"], "“1.5 GB” isn’t a limit such as 1 GB for 24 h or 500 MB a day."),
        (&["limit", "Travel", "a.com", "/Applications/Chat.app", "1", "GB", "a", "day"], "“a.com” isn’t an app."),
        (
            &["limit", "Travel", "Chat", "1", "GB", "a", "day"],
            "“Chat” isn’t a site such as youtube.com, or the full path of an app",
        ),
        (&["slow", "*", "example.com", "to", "1.1", "MB"], "“1.1 MB” isn’t a speed such as 1.1 Mbit/s."),
        (
            &["add-blocklist", "http://example.com/ads.txt"],
            "isn’t the purpose, the https address or the name of a list.",
        ),
        (&["add-streaming-site", "My TV", "*.com"], "“*.com” isn’t an address such as *.example.com."),
        (&["slow", "streaming", "to", "fast"], "“fast” isn’t a speed such as 1.1 Mbit/s."),
        (&["add-network", "Travel", "Hotel", "192.168.1.1"], "“192.168.1.1” isn’t the hardware address of a router"),
        (&["add-network", "Travel", ""], "The network needs a name on a single line, such as Home."),
        (&["add-network", "Travel", " \t"], "The network needs a name on a single line, such as Home."),
        (
            &["add-network", "Travel", "Ho\nme", "a4:91:b1:00:11:22"],
            "The network needs a name on a single line, such as Home.",
        ),
        (&["log", "--country", "Sri Lanka"], "“Sri Lanka” isn’t a country’s two letters such as LK."),
        (&["schedule", "Travel"], "\n  doorman schedule <name> <times>"),
        (&["log", "--search"], "--search needs a value."),
        (
            &["log", "--sort", "size"],
            "“size” isn’t a column: program, site, country, times, duration, data, speed or last.",
        ),
        (&["log", "--regex-in", "size", "1"], "“size” isn’t a column: program, site, country, times, duration, data"),
        (&["log", "--regex-in", "site"], "--regex-in needs a value."),
        (&["log", "--group-by", "color"], "“color” isn’t a kind of group: app, site, host, country, date or decision."),
        (&["log", "--faster-than", "fast"], "“fast” isn’t a speed such as 1.1 Mbit/s."),
        (
            &["pause", "*", "*", "above", "5", "Mbit/s", "over", "601", "s", "for", "1", "h"],
            "“601” isn’t a number of seconds from 1 to 600.",
        ),
        (&["--rules"], "--rules needs a value."),
    ] {
        assert!(mistake(arguments).contains(part), "{arguments:?}: {}", mistake(arguments));
        assert!(mistake(arguments).ends_with("doorman help all"), "{}", mistake(arguments));
    }
}

#[test]
fn rejects_wrong_arguments() {
    for arguments in [
        &["run", "now"][..],
        &["allow"],
        &["allow", "/usr/bin/curl", "*", "more"],
        &["allow", "/usr/bin/curl", "until"],
        &["allow", "*", "until", "quit"],
        &["remove", "/usr/bin/curl", "until", "18:00"],
        &["profile"],
        &["import-blocklist", "ads.txt"],
        &["import-blocklist", "a/b", "ads.txt"],
        &["slow", "*", "*.example.com"],
        &["slow", "to", "1.1", "Mbit/s"],
        &["slow", "*", "*.example.com", "to", "1.1"],
        &["slow", "*.example.com", "to", "1.1", "Mbit/s"],
        &["pause", "*", "*.example.com", "above", "5", "Mbit/s"],
        &["pause", "*", "above", "5", "Mbit/s", "for", "1", "h"],
        &["pause", "*", "*.example.com", "for", "1", "h"],
        &["limit", "Travel"],
        &["add-network", "Travel"],
        &["add-profile", "Travel"],
        &["status", "--new"],
        &["--profile", "Travel"],
        &["--profile", "Travel", "status"],
        &["do"],
    ] {
        mistake(arguments);
    }
}

/// An AI would only find out when it fails.
#[test]
fn the_skill_names_commands_that_exist() {
    let skill = include_str!("../Resources/SKILL.md");
    let commands: Vec<&str> = skill.split('`').filter(|part| part.starts_with("doorman ")).collect();
    assert!(commands.len() >= 8);
    for command in commands {
        let words = command_line::split(&command.replace("<command>", "rules").replace(['<', '>'], "")).unwrap();
        assert!(Options::parse(&words[1..]).is_ok(), "{command}");
    }
}

/// Everything in the help works as it says.
#[test]
fn the_help_shows_every_command() {
    let words = [
        "run",
        "status",
        "log",
        "data",
        "rules",
        "allow",
        "block",
        "remove",
        "slow",
        "pause",
        "proxies",
        "proxy",
        "profiles",
        "profile",
        "add-profile",
        "remove-profile",
        "kind",
        "limit",
        "schedule",
        "unschedule",
        "add-network",
        "remove-network",
        "blocklists",
        "add-blocklist",
        "remove-blocklist",
        "blocklist-format",
        "check-blocklist",
        "import-blocklist",
        "show-blocklist",
        "remove-from-blocklist",
        "delete-blocklist",
        "keep-log",
        "settings",
        "set",
        "do",
        "help",
    ];
    for word in words {
        let is_shown =
            |line: &str| line.trim().strip_prefix("doorman ").and_then(|rest| rest.split(' ').next()) == Some(word);
        assert!(HELP.lines().any(is_shown), "{word}");
    }
    for help in [HELP.clone(), for_windows(&HELP)] {
        let examples = help.split_once("EXAMPLES\n").unwrap().1;
        let examples: Vec<&str> = examples.lines().filter_map(|line| line.trim().strip_prefix("doorman ")).collect();
        assert!(examples.len() >= 8);
        for example in examples {
            let words = command_line::split(example).unwrap();
            assert!(
                Options::parse(&words).is_ok(),
                "{example}: {}",
                mistake(&words.iter().map(String::as_str).collect::<Vec<_>>())
            );
        }
        assert!(help.lines().all(|line| line.chars().count() <= 110), "fits into a window");
    }
}

/// People see it first.
#[test]
fn the_short_help_is_short_and_its_examples_work() {
    for help in [SHORT_HELP.clone(), for_windows(&SHORT_HELP)] {
        assert!(help.lines().count() < 30 && help.lines().all(|line| line.chars().count() <= 100));
        let examples = help.lines().filter_map(|line| line.strip_prefix("  doorman ")?.split_once("  "));
        let examples: Vec<(&str, &str)> = examples.collect();
        assert!(examples.len() >= 12, "{examples:?}");
        for (example, meaning) in examples {
            assert!(Options::parse(command_line::split(example).unwrap()).is_ok(), "{example}");
            let column = "  doorman ".len() + example.len() + 2 + meaning.len() - meaning.trim_start().len();
            assert_eq!(column, 58, "{example}");
        }
    }
    assert_eq!(
        (command(&[]), command(&["help"]), command(&["help", "all"])),
        (Command::Help, Command::Help, Command::AllHelp)
    );
}

/// Windows hands over one text, and the program takes it apart itself. These are the rules of Microsoft's own programs.
#[test]
fn words_reach_a_program_on_windows_as_they_are() {
    for (word, passed) in [
        ("block", "block"),
        ("", r#""""#),
        ("*", "*"),
        (r"C:\Windows\System32\curl.exe", r"C:\Windows\System32\curl.exe"),
        (r"C:\Program Files\Slack\slack.exe", r#""C:\Program Files\Slack\slack.exe""#),
        (r"C:\Program Files\", r#""C:\Program Files\\""#),
        (r#"say "hi""#, r#""say \"hi\"""#),
        (r#"a\"b"#, r#""a\\\"b""#),
    ] {
        assert_eq!(command_line::join_for_windows(&[word]), passed, "{word}");
    }
    assert_eq!(command_line::join_for_windows(&["profile", "At work", "ask"]), r#"profile "At work" ask"#);
}
