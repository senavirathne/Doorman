//! What macOS shows to whoever has to approve a change. It continues “Doorman is trying to”.

use std::path::Path;

use doorman::{Ask, Changes, LogSize, Moment, NotChanged, OS, Options, Question, SignIn, command_line};

fn now() -> Moment {
    "2026-12-24 14:00:00".parse().unwrap()
}

/// What Doorman's log has.
fn log() -> LogSize {
    "2026-12-01 3000000\n2026-12-24 1000000\n".parse().unwrap()
}

fn asked_by(words: &[&str], by: &str) -> Result<Question, String> {
    let list = "ads.example.com\ntrack.example.com # a tracker\n*.metrics.example\nb.example\n";
    let (router, file) = (|| Ok("a4:91:b1:00:11:22".parse().unwrap()), |_: &Path| Ok(list.to_string()));
    let rules = Path::new("/nowhere/doorman.rules");
    let changes = Changes { rules, now: now(), router: &router, file: &file, settings: None };
    Question::new(&Options::parse(words).unwrap().step, &changes, Some(&log()), by)
}

/// As someone types it in Terminal.
fn text(command: &str) -> String {
    let words = command_line::split(command).unwrap();
    let question = asked_by(&words.iter().map(String::as_str).collect::<Vec<_>>(), "").unwrap();
    assert_eq!(question.list, None, "it fits");
    question.text
}

#[test]
fn it_says_each_change_in_plain_words() {
    for (command, expected) in [
        ("block /usr/bin/curl example.com", "block curl (/usr/bin/curl) at example.com"),
        ("allow '/Applications/Web Browser.app'", "allow Web Browser everywhere"),
        ("allow '/Applications/Mail .app'", "allow Mail  (/Applications/Mail .app) everywhere"),
        ("allow /Applications/Mail.app site:facebook.com", "allow Mail at Facebook"),
        ("block '*' ads.example.com until 2026-12-24 18:00", "block every app at ads.example.com until 18:00"),
        ("block /Applications/Chat.app calls", "block calls and games in Chat"),
        ("allow /usr/bin/curl calls until quit", "allow calls and games in curl (/usr/bin/curl) until it quits"),
        ("remove /Applications/Chat.app calls", "remove the rule for calls and games in Chat"),
        ("--profile Travel block '*'", "block every app everywhere, in the profile “Travel”"),
        ("remove /Applications/Mail.app a.com", "remove the rule for Mail at a.com"),
        (
            "slow '*' Instagram to 1.1 Mbit/s",
            "slow down every app at *.cdninstagram.com and instagram*.fbcdn.net to 1.1 Mbit/s",
        ),
        ("slow '*' a.com never", "give every app at a.com its full speed again"),
        ("proxy add work socks5://me:secret@127.0.0.1", "add the proxy “work”, socks5://me@127.0.0.1:1080"),
        ("proxy remove work", "remove the proxy “work”"),
        ("proxy use work /Applications/Mail.app", "send Mail through the proxy “work” everywhere"),
        (
            "proxy use work '*' facebook.com country:DE 203.0.113.7:22",
            "send every app through the proxy “work” at Facebook, Germany and 203.0.113.7:22",
        ),
        ("proxy use none /Applications/Mail.app", "let Mail connect without a proxy everywhere"),
        ("proxy forget /Applications/Mail.app a.com", "forget which proxy is for Mail at a.com"),
        ("slow streaming to 1.1 Mbit/s", "slow down the videos of all streaming sites to 1.1 Mbit/s"),
        ("slow streaming never", "give the videos of all streaming sites their full speed again"),
        (
            "pause '*' '*' above 1.34 Mbit/s over 120 s for 30 min",
            "block a site for 30 min whenever any app downloads more than 20.1 MB in 120 s from there",
        ),
        ("pause /Applications/Chat.app a.com never", "no longer stop large downloads of Chat at a.com"),
        (
            "add-profile Travel allow-list",
            "add the profile “Travel”, in which only the apps that you allow can connect",
        ),
        ("remove-profile Travel", "remove the profile “Travel” with its rules"),
        ("profile Travel", "use the profile “Travel”"),
        ("kind Travel ask", "ask about each app without a rule in the profile “Travel”"),
        ("off", "turn itself off, so that every app can connect"),
        ("on", "turn itself on again"),
        ("quit", "quit, so that every app can connect"),
        ("uninstall", "uninstall itself, and keep your rules for the next time"),
        ("uninstall everything", "uninstall itself, with all your rules, profiles and lists"),
        ("reset rules", "delete all your rules, profiles, lists and proxies, so that every app can connect"),
        ("reset history", "delete the log of connections and the data use, so that data limits start again"),
        (
            "reset everything",
            "delete your rules, profiles, lists and proxies, its log and the data use, as if it were new",
        ),
        ("do 'undo all'", "take back what an AI has changed"),
        ("limit Travel 1 GB for 24 h", "limit the profile “Travel” to 1 GB for 24 h"),
        ("limit Travel YouTube 500 MB a day", "limit YouTube in the profile “Travel” to 500 MB a day"),
        ("limit Travel /Applications/Chat.app 1 GB a day", "limit the app Chat in the profile “Travel” to 1 GB a day"),
        (
            "limit Travel /usr/bin/curl a.com 1 GB a day",
            "limit a.com in curl (/usr/bin/curl) in the profile “Travel” to 1 GB a day",
        ),
        ("limit Travel /Applications/Chat.app none", "remove the limit of the app Chat in the profile “Travel”"),
        ("limit Travel none", "remove the limit of the profile “Travel”"),
        ("schedule Work mon-fri 09:00-17:00", "use the profile “Work” by itself, Monday to Friday, 09:00 to 17:00"),
        (
            "schedule Travel 2026-12-25 18:00 to 2026-12-27 08:00",
            "use the profile “Travel” by itself, tomorrow 18:00 to 27 December 08:00",
        ),
        (
            "unschedule Work mon-fri 09:00-17:00",
            "no longer use the profile “Work” by itself, Monday to Friday, 09:00 to 17:00",
        ),
        ("schedule Work never", "no longer use the profile “Work” at set times"),
        ("schedule off daily 22:00-06:00", "turn itself off, so that every app can connect, Every day, 22:00 to 06:00"),
        ("unschedule off daily 22:00-06:00", "no longer turn itself off, Every day, 22:00 to 06:00"),
        ("schedule Work sat 18:00-24:00", "use the profile “Work” by itself, Saturday, 18:00 to 24:00"),
        ("schedule off never", "no longer turn itself off at set times"),
        ("add-network Work Office", "use the profile “Work” by itself on this network, “Office”"),
        ("remove-network Work Office", "no longer use the profile “Work” by itself on the network “Office”"),
        ("add-streaming-site TV '*.tv.example'", "slow down the videos of “TV” from *.tv.example too"),
        ("remove-streaming-site YouTube", "no longer slow down the videos of “YouTube”"),
        ("reset-streaming-sites", "go back to its own list of streaming sites"),
        ("add-blocklist Gambling", "block what is on the list “Gambling”"),
        ("remove-blocklist https://a.com/ads.txt", "no longer block what is on the list “https://a.com/ads.txt”"),
        (
            "import-blocklist 'My ads' list.txt",
            "block the 4 entries of the list “My ads”, such as ads.example.com, track.example.com and *.metrics.example",
        ),
        ("remove-from-blocklist 'My ads' a.com", "no longer block “a.com” because of the list “My ads”"),
        ("delete-blocklist 'My ads'", "delete the list “My ads”, so that it blocks nothing any more"),
        (
            "add-ai-app /Applications/Chat.app",
            "let every program, and so an AI, block or slow down Chat without asking you",
        ),
        ("remove-ai-app /Applications/Chat.app", "no longer let programs block or slow down Chat without asking you"),
        ("keep-log 7 days", "delete connections from its log after 7 days. That deletes those from 1 December now"),
        ("keep-log 20 MB", "delete the oldest connections once its log is larger than 20 MB"),
        (
            "keep-log forever",
            "keep all connections and the data use of all apps and sites forever. \
             The log then grows without end and can take a lot of disk space. It has 4.0 MB now",
        ),
    ] {
        assert_eq!(text(command), expected, "{command}");
    }
}

/// A Mac refuses it before anybody has to approve it.
#[test]
#[cfg(windows)]
fn it_says_what_strict_mode_does() {
    assert_eq!(text("strict on"), "turn strict mode on, so that nothing connects while it can’t check it");
    assert_eq!(text("strict off"), "turn strict mode off, so that apps can connect while it can’t check them");
}

/// Such a change would do nothing, or only take a rule away that still counts. Removing what older versions let through
/// works.
#[test]
fn nobody_is_asked_about_a_time_that_never_comes() {
    let ask = |command: &str| {
        let words = command_line::split(command).unwrap();
        asked_by(&words.iter().map(String::as_str).collect::<Vec<_>>(), "").map(drop)
    };
    let is_over = "That time is over already, so choose a later one.";
    let no_day = |day: &str, last: &str| format!("There is no day {day}. That month ends on {last}.");
    for (command, problem) in [
        ("allow /usr/bin/curl a.org until 2020-01-01 10:00", is_over.to_string()),
        ("block /usr/bin/curl a.org until 2026-12-24 14:00", is_over.to_string()),
        ("limit Travel 1 GB until 2020-01-01 10:00", is_over.to_string()),
        ("limit Travel a.org 500 MB a day until 2026-12-24 13:59", is_over.to_string()),
        ("schedule Travel 2026-12-23 18:00 to 2026-12-24 14:00", is_over.to_string()),
        ("schedule off 2026-12-23 18:00-19:00", is_over.to_string()),
        ("allow /usr/bin/curl until 2027-02-30 10:00", no_day("2027-02-30", "2027-02-28")),
        ("limit Travel 1 GB until 2028-02-30 10:00", no_day("2028-02-30", "2028-02-29")),
        ("schedule Travel 2027-02-30 18:00 to 2027-02-31 08:00", no_day("2027-02-30", "2027-02-28")),
        ("schedule Travel 2027-01-30 18:00 to 2027-02-31 08:00", no_day("2027-02-31", "2027-02-28")),
        ("schedule Travel 2027-04-31 22:00-06:00", no_day("2027-04-31", "2027-04-30")),
        ("do 'block /usr/bin/curl' 'allow /usr/bin/curl until 2020-01-01 10:00'", format!("step 2: {is_over}")),
    ] {
        assert_eq!(ask(command), Err(problem), "{command}");
    }
    for command in [
        "allow /usr/bin/curl a.org until 2026-12-24 14:01",
        "allow /usr/bin/curl a.org until 2028-02-29 10:00",
        "limit Travel 1 GB until 2026-12-24 14:01",
        "limit Travel 1 GB until 14:00", // tomorrow
        "schedule Travel 2026-12-23 18:00 to 2026-12-24 14:01",
        "remove allow /usr/bin/curl a.org until 2020-01-01 10:00",
        "remove allow /usr/bin/curl a.org until 2027-02-30 10:00",
        "unschedule Travel 2026-02-30 18:00 to 2026-02-31 08:00",
    ] {
        assert_eq!(ask(command), Ok(()), "{command}");
    }
}

/// Such a rule would look right and never apply.
#[test]
fn nobody_is_asked_about_a_place_that_cannot_exist() {
    let ask = |command: &str| {
        let words = command_line::split(command).unwrap();
        asked_by(&words.iter().map(String::as_str).collect::<Vec<_>>(), "").map(drop)
    };
    let no_host = |host: &str| {
        format!("There can’t be a host {host}. Write a name such as example.com, or an address such as 203.0.113.7.")
    };
    let no_port = |host: &str| format!("There is no port 0. Write one from 1 to 65535, such as {host}:443.");
    for (command, problem) in [
        ("block /usr/bin/curl 300.1.1.1", no_host("300.1.1.1")),
        ("allow /usr/bin/curl 1.2.3", no_host("1.2.3")),
        ("block /usr/bin/curl '*.300.1.1'", no_host("*.300.1.1")),
        ("block /usr/bin/curl -example-.com", no_host("-example-.com")),
        ("block /usr/bin/curl www.example-.co.uk", no_host("www.example-.co.uk")),
        ("block /usr/bin/curl 'ads*.-x-.com'", no_host("ads*.-x-.com")),
        ("block /usr/bin/curl site:-x-.com", no_host("site:-x-.com")),
        ("slow '*' a.com 300.1.1.1 to 1 Mbit/s", no_host("300.1.1.1")),
        ("pause /usr/bin/curl 300.1.1.1 above 5 Mbit/s for 1 h", no_host("300.1.1.1")),
        ("limit Travel -example-.com 1 GB a day", no_host("site:-example-.com")),
        ("add-streaming-site TV -example-.com", no_host("*.-example-.com")),
        ("proxy use work /usr/bin/curl 300.1.1.1", no_host("300.1.1.1")), // it would go without the proxy
        ("proxy use work '*' a.com -example-.com", no_host("site:-example-.com")),
        ("block /usr/bin/curl example.com:0", no_port("example.com")),
        ("block /usr/bin/curl 203.0.113.7:0", no_port("203.0.113.7")),
        ("slow '*' '*:0' to 1 Mbit/s", no_port("*")),
    ] {
        assert_eq!(ask(command), Err(problem), "{command}");
    }
    // Some sites have names such as foo-.example.com for their users.
    for place in [
        "nas",
        "nas:5000",
        "nas.local",
        "foo-.example.com",
        "_x._tcp.example.com",
        "xn--mnchen-3ya.de",
        "1und1.de",
        "123.example.com",
        "example.com:65535",
        "203.0.113.7",
        "203.0.113.0/24",
        "203.0.113.*",
        "[2001:db8::1]:443",
        "ads.*",
        "*-x-*.com",
        "calls",
    ] {
        assert_eq!(ask(&format!("block /usr/bin/curl '{place}'")), Ok(()), "{place}");
    }
    for command in [
        "remove /usr/bin/curl 300.1.1.1",
        "remove block /usr/bin/curl example.com:0",
        "slow '*' 300.1.1.1 never",
        "pause '*' -example-.com never",
        "limit Travel -example-.com none",
        "remove-streaming-site TV -example-.com",
    ] {
        assert_eq!(ask(command), Ok(()), "{command}");
    }
}

/// So one password is enough for an AI that sets up a lot.
#[test]
fn several_changes_are_one_question() {
    let changes =
        ["do", "block '*' ads.example.com", "block '*' track.example.com", "block /usr/bin/curl", "profile Travel"];
    let expected = "\
make these 3 changes:
1. block every app at ads.example.com and track.example.com
2. block curl (/usr/bin/curl) everywhere
3. use the profile “Travel”

Asked by claude, Terminal";
    let by = "/opt/bin/claude < /bin/zsh < /System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";
    assert_eq!(asked_by(&changes, by).unwrap(), Question { text: expected.to_string(), list: None });
    assert_eq!(asked_by(&["do", "profile Travel"], "").unwrap().text, "use the profile “Travel”");
}

/// macOS shows 512 characters and drops the others without a word. A program could hide a change there.
#[test]
fn a_long_question_comes_with_a_list_to_read_first() {
    let ask = |steps: Vec<String>| {
        asked_by(&["do"].into_iter().chain(steps.iter().map(String::as_str)).collect::<Vec<_>>(), "/opt/claude")
    };
    let apps = |count: usize| (1..=count).map(|number| format!("block /Applications/App{number}.app a.com")).collect();
    let short = ask(apps(12)).unwrap();
    assert!(short.list.is_none() && short.text.encode_utf16().count() <= 512, "{short:?}");
    let Question { text, list } = ask(apps(40)).unwrap();
    assert_eq!(text, "make the 40 changes that you have just read\n\nAsked by claude");
    let list = list.unwrap();
    assert!(
        list.starts_with("Asked by claude\n\n1. block App1 at a.com\n2. ")
            && list.ends_with("\n40. block App40 at a.com"),
        "{list}"
    );
    assert!(ask(apps(300)).unwrap_err().starts_with("That is too much for one question."));

    // Many hosts are one change, and all of them are there.
    let hosts = (1..=200).map(|number| format!("block '*' a{number}.example.com")).collect();
    let Question { text, list } = ask(hosts).unwrap();
    assert_eq!(text, "make the change that you have just read\n\nAsked by claude");
    let list = list.unwrap();
    assert!(
        list.starts_with("Asked by claude\n\nblock every app at a1.example.com, ")
            && list.ends_with(" and a200.example.com"),
        "{list}"
    );
    let long_name = format!("/Applications/{}.app", "a".repeat(600));
    assert!(asked_by(&["block", &long_name], "").unwrap().list.is_some());
}

/// Invisible letters, and those that turn the text around, could make it say something else.
#[test]
fn it_shows_odd_letters_as_what_they_are() {
    let odd = asked_by(&["block", "/tmp/Safe\u{202e}ppa.live\u{200b}.app"], "/tmp/\u{2066}good\u{2069}").unwrap();
    let expected = "\
block Safe\\u{202e}ppa.live\\u{200b} (/tmp/Safe\\u{202e}ppa.live\\u{200b}.app) everywhere

Asked by \\u{2066}good\\u{2069}";
    assert_eq!(odd.text, expected);
    assert_eq!(text("profile 'Zürich – Café 🚆'"), "use the profile “Zürich – Café 🚆”");
}

/// Otherwise a name could look like more than a name.
#[test]
fn quotes_in_a_name_do_not_end_it() {
    let text = text("add-profile 'Home”, and nothing else “' ask");
    assert_eq!(text, "add the profile “Home', and nothing else '”, which asks about each app");
}

/// To the program that shows it, which reads one line.
#[test]
fn it_travels_on_one_line() {
    let changes = |count: usize| {
        (0..count).map(|number| format!("block /usr/bin/curl {number}.example.com until 18:0{}", number % 10))
    };
    for count in [2, 60] {
        let words: Vec<String> = ["do".to_string()].into_iter().chain(changes(count)).collect();
        let question = asked_by(&words.iter().map(String::as_str).collect::<Vec<_>>(), "/opt/claude & Söhne").unwrap();
        assert_eq!(question.list.is_some(), count == 60);
        let ask = Ask::new(question);
        let line = ask.encode();
        assert!(!line.contains('\n') && ask.question.text.contains('\n'), "{line}");
        assert_eq!(Ask::decode(&line), ask);
    }
}

/// Any program can end without a problem, such as when another one tells it to quit.
#[test]
fn only_the_program_that_got_the_question_can_say_yes() {
    let question = asked_by(&["off"], "").unwrap();
    let (ask, other) = (Ask::new(question.clone()), Ask::new(question));
    let shown = Ask::decode(&ask.encode());
    assert!(ask.outcome(&shown.reply(Ok(true))).is_ok());
    assert!(matches!(ask.outcome(&shown.reply(Ok(false))), Err(NotChanged::Cancelled)));
    for reply in ["", "yes", "yes ", &other.reply(Ok(true)), &(shown.reply(Ok(true)) + "0")] {
        assert!(matches!(ask.outcome(reply), Err(NotChanged::Problem(_))), "{reply}");
    }
    let problem = ask.outcome(&shown.reply(Err("Nobody is logged in.".to_string()))).unwrap_err();
    assert_eq!(problem.to_string(), format!("{OS} can’t ask for the approval: Nobody is logged in."));
}

/// Windows only gives what someone has typed, and the firewall checks that itself. So the program doesn't get the code, and
/// can't say yes.
#[test]
fn on_windows_only_a_sign_in_counts() {
    let ask = Ask::new(asked_by(&["off"], "").unwrap());
    let shown = Ask::decode(&ask.question.encode());
    assert_eq!(shown.question, ask.question);
    assert!(matches!(ask.outcome(&shown.reply(Ok(true))), Err(NotChanged::Problem(_))));
    assert!(matches!(ask.outcome(&shown.reply(Ok(false))), Err(NotChanged::Cancelled)));
    let sign_in = SignIn { package: 7, credentials: vec![0, 10, 255] };
    assert_eq!(sign_in.encode(), "sign-in 7 000aff");
    assert_eq!(SignIn::decode("sign-in 7 000aff"), Some(sign_in));
    for line in ["", "no", "yes", "sign-in", "sign-in 7", "sign-in 7 0", "sign-in 7 zz", "sign-in 7 é", "sign-in x 00"]
    {
        assert_eq!(SignIn::decode(line), None, "{line}");
    }
}

#[test]
fn the_dialog_for_a_password_has_whole_sentences() {
    let text = |by: &str| asked_by(&["profile", "Travel"], by).unwrap().for_password(false).unwrap();
    assert_eq!(text(""), "Doorman is trying to use the profile “Travel”.");
    assert_eq!(text("/opt/claude"), "Doorman is trying to use the profile “Travel”.\n\nAsked by claude.");
}

/// Such as when somebody looks into the log.
#[test]
fn nobody_sees_what_someone_has_typed() {
    let shown = format!("{:?}", SignIn { package: 7, credentials: b"secret".to_vec() });
    assert_eq!(shown, "SignIn { package: 7, .. }");
}

#[test]
fn it_names_only_the_programs_next_to_the_command() {
    let by = "/bin/zsh < /opt/claude < /bin/bash < /opt/agent < /Applications/Terminal.app/Contents/MacOS/Terminal < /opt/more";
    let text = asked_by(&["off"], by).unwrap().text;
    assert!(text.ends_with("\n\nAsked by claude, agent, Terminal"), "{text}");
    let on_windows = r"C:\Program Files\Git\bin\bash.exe < C:\Tools\claude.exe < C:\Windows\System32\cmd.exe < C:\Tools\WindowsTerminal.exe";
    let text = asked_by(&["off"], on_windows).unwrap().text;
    assert!(text.ends_with("\n\nAsked by claude.exe, WindowsTerminal.exe"), "{text}");
}
