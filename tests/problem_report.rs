//! What people send when something goes wrong, and how.

use std::io;

use doorman::{About, Facts, LoggedConnection, MailAddress, PC, ProblemReport, State, VERSION, latest_connections};

/// Of a Mac whose own addresses are 192.168.1.5 and 2001:db8::5, and that knows the network of a hotel.
fn facts() -> Facts {
    Facts {
        about: About {
            installed: "2026-12-22 23:10:05".parse().ok(),
            updated: "2026-12-25 18:20:30".parse().ok(),
            system: "macOS 26.1, Apple silicon".to_string(),
        },
        state: State::On,
        problems: Ok(Vec::new()),
        connections: None,
        own_addresses: ["192.168.1.5", "2001:db8::5"].map(|address| address.parse().unwrap()).to_vec(),
        networks: vec!["Hotel Zur Post".to_string()],
    }
}

fn report(what: &str, facts: &Facts) -> String {
    ProblemReport::new(what, facts).to_string()
}

/// The part after its first line is a block of code on GitHub, so nothing in it means anything there.
#[test]
fn has_what_helps_and_nothing_about_what_someone_does() {
    let text = report("My chat can't connect.", &facts());
    let expected = format!(
        "My chat can't connect.

    Doorman {VERSION} is on
    macOS 26.1, Apple silicon
    Installed: 2026-12-22 23:10
    Updated: 2026-12-25 18:20

Latest errors of the firewall: none
"
    );
    assert_eq!(text, expected);
    for (state, words) in [(State::Off, "is off"), (State::NotRunning, "isn’t running")] {
        let text = report("My chat can't connect.", &Facts { state, ..facts() });
        assert!(text.contains(&format!("Doorman {VERSION} {words}\n")), "{text}");
    }
    let error = Err(io::Error::other("Permission denied"));
    let text = report("Help", &Facts { problems: error, ..facts() });
    assert!(text.ends_with("Latest errors of the firewall: can’t be read, Permission denied\n"), "{text}");
}

#[test]
fn has_the_errors_of_the_firewall() {
    let problems =
        ["2026-12-25 20:31 can't save the data use: No space left", "2026-12-25 20:32 no way from 10.0.0.7:80"];
    let text = report("Help", &Facts { problems: Ok(problems.map(String::from).to_vec()), ..facts() });
    let expected = "Latest errors of the firewall:

    2026-12-25 20:31 can't save the data use: No space left
    2026-12-25 20:32 no way from [address]:80
";
    assert!(text.ends_with(expected), "an earlier address of the Mac could be among them: {text}");
}

/// Someone can have mistyped the path. An app that is gone by now can still be in the log.
#[test]
fn is_about_an_app_that_is_there_or_was() {
    let line = "2026-12-25 20:31:05\t2\tallow\t/Applications/Nope.app\t-\tchat.example.com\t93.184.216.34:443\t-\t1\t2";
    let check = |app: &str, connections: io::Result<Vec<LoggedConnection>>| {
        Facts { connections: Some((app.parse().unwrap(), connections)), ..facts() }.check()
    };
    let expected =
        "There is no app at /Applications/Nope.app, and it has had no connections lately. Check the path.".to_string();
    assert_eq!(check("/Applications/Nope.app", Ok(Vec::new())), Err(expected));
    assert_eq!(check("/Applications/Nope.app", Ok(vec![line.parse().unwrap()])), Ok(()));
    assert_eq!(check("/Applications/Nope.app", Err(io::Error::other("the firewall is off"))), Ok(()), "who knows");
    assert_eq!(check("/usr", Ok(Vec::new())), Ok(()), "it is there");
    assert_eq!(facts().check(), Ok(()));
}

/// They show which sites an app contacts, so someone has to ask for them.
#[test]
fn can_have_the_latest_connections_of_an_app() {
    let chat = "/Applications/Chat.app/Contents/Frameworks/Helper";
    let lines = [
        format!("2026-12-25 20:31:05\t2\tallow\t{chat}\t-\tchat.example.com\t93.184.216.34:443\t-\t1200\t34000"),
        format!("2026-12-25 20:31:09\t0\tblock\t{chat}\t-\t-\t[2001:db8::7]:5222\t-\t0\t0\t-\tAds"),
        format!("2026-12-25 20:32:00\t1\tallow\t{chat}\t-\t-\t1.2.3.4:443\t-\t5\t6\t-\t-\t-\t0\t0\twork-of-anna"),
    ];
    let connections = Ok(lines.map(|line| line.parse().unwrap()).to_vec());
    let app = "/Applications/Chat.app".parse().unwrap();
    let text = report("Help", &Facts { connections: Some((app, connections)), ..facts() });
    let expected = "Latest connections of Chat:

    2026-12-25 20:31:05 allow chat.example.com:443 (93.184.216.34), 2 s, 1 KB sent, 34 KB received
    2026-12-25 20:31:09 block [2001:db8::7]:5222, by the list Ads
    2026-12-25 20:32:00 allow 1.2.3.4:443, through a proxy, 1 s, 5 B sent, 6 B received
";
    assert!(text.ends_with(expected), "{text}");
}

#[test]
fn takes_the_latest_connections_of_an_app_and_its_helpers() {
    let line = |second: u32, program: &str| {
        let line = format!("2026-12-25 20:31:{second:02}\t2\tallow\t{program}\t-\t-\t1.2.3.4:443\t-\t0\t0");
        line.parse::<LoggedConnection>().unwrap()
    };
    let helper = "/Applications/Chat.app/Contents/Frameworks/Helper";
    let log = (0..30).flat_map(|second| [line(second, helper), line(second, "/Applications/Chat.app.old")]);
    let latest = latest_connections(&"/Applications/Chat.app".parse().unwrap(), log);
    let seconds: Vec<u8> = latest.iter().map(|connection| connection.start.second).collect();
    assert_eq!(seconds, (10..30).collect::<Vec<u8>>());
}

#[test]
fn leaves_out_who_and_where_someone_is() {
    for (words, expected) in [
        ("/Users/anna/Applications/Chat.app is slow", "~/Applications/Chat.app is slow"),
        ("“/Users/anna” and /Users/Shared/Chat.app", "“~” and /Users/Shared/Chat.app"),
        (r"C:\Users\Ada Lovelace\Tools\Chat.exe is slow", r"~\Tools\Chat.exe is slow"),
        (r"“C:\Users\Ada” and c:\users\Public\Chat.exe", r"“~” and c:\users\Public\Chat.exe"),
        ("D:/Users/Ada is full", "~ is full"),
        ("from 192.168.1.5:50123 or 2001:db8::5.", &format!("from [this {PC}]:50123 or [this {PC}].")),
        ("from [2001:db8::5]:443 to 93.184.216.34", &format!("from [[this {PC}]]:443 to 93.184.216.34")),
        ("at Hotel Zur Post, a4:91:b1:00:11:22", "at [network], [router]"),
        ("Hotel Zur Postbank isn't a network", "Hotel Zur Postbank isn't a network"),
        ("socks5://anna:secret@example.com:1080", "socks5://[name and password]@example.com:1080"),
        ("since 0.7.5, at 20:31:05, std::io", "since 0.7.5, at 20:31:05, std::io"),
    ] {
        assert!(report(words, &facts()).starts_with(&format!("{expected}\n\n")), "{words}");
    }
}

/// Such as `title=…&body=…`.
fn fields(link: &str) -> Vec<(String, String)> {
    form_urlencoded::parse(link.split_once('?').unwrap().1.as_bytes()).into_owned().collect()
}

fn pair(name: &str, value: &str) -> (String, String) {
    (name.to_string(), value.to_string())
}

#[test]
fn opens_as_an_issue_or_as_a_mail() {
    let report = ProblemReport::new("  My chat can't connect + rings.\r\nSince today.", &facts());
    let (title, text) = ("My chat can't connect + rings.", report.to_string());
    assert!(text.starts_with("My chat can't connect + rings.\nSince today.\n\n"), "{text}");
    let issue = report.issue();
    assert!(issue.address.starts_with("https://github.com/senavirathne/Doorman/issues/new?title=My%20chat%20"));
    assert_eq!((fields(&issue.address), issue.has_text), (vec![pair("title", title), pair("body", &text)], true));

    let mail = report.mail(&"reports+doorman@example.com".parse().unwrap());
    assert!(mail.address.starts_with("mailto:reports+doorman@example.com?subject=Doorman%3A%20My%20chat%20"));
    let expected = [pair("subject", &format!("Doorman: {title}")), pair("body", &text.replace('\n', "\r\n"))];
    assert_eq!((fields(&mail.address), mail.has_text), (expected.to_vec(), true));
}

/// GitHub asks people to sign in first, and then forgets a report that is too long.
#[test]
fn a_long_report_has_no_place_in_a_link() {
    let what = format!("{} end", "My chat can't connect. ".repeat(300));
    let report = ProblemReport::new(&what, &facts());
    for link in [report.issue(), report.mail(&"a@example.com".parse().unwrap())] {
        let [(_, title)] = &fields(&link.address)[..] else { panic!("only the title: {}", link.address) };
        assert!(!link.has_text && title.ends_with("connect. My chat…") && title.chars().count() < 95, "{title}");
    }
    let longest = |text: &str| {
        let fits = |count: &usize| ProblemReport::new(&text.repeat(*count), &facts()).issue().has_text;
        ProblemReport::new(&text.repeat((1..).take_while(fits).last().unwrap()), &facts()).issue().address.len()
    };
    let [spaces, letters] = ["a b ".repeat(10), "abcdefghij".repeat(5)].map(|text| longest(&text));
    assert!((4_800..5_100).contains(&spaces) && (7_100..7_500).contains(&letters), "{spaces} {letters}");
}

/// Whatever else is in the file, the mail goes nowhere else.
#[test]
fn takes_a_single_mail_address_and_nothing_else() {
    for right in ["reports@example.com", "a.b+doorman-1@mail.example.co.uk\n"] {
        assert_eq!(right.parse::<MailAddress>().unwrap().to_string(), right.trim());
    }
    for wrong in [
        "",
        "reports",
        "reports@example",
        "@example.com",
        "reports@.com",
        "a@example.com\nb@example.com",
        "a@example.com, b@example.com",
        "Reports <a@example.com>",
        "a@example.com?bcc=b@example.com",
        "a@example.com&body=x",
        "a%0A@example.com",
        "a@b@example.com",
        "# For reports\na@example.com",
        "404: Not Found",
    ] {
        assert!(wrong.parse::<MailAddress>().is_err(), "{wrong}");
    }
    assert!(format!("{}@example.com", "a".repeat(300)).parse::<MailAddress>().is_err());
}
