//! What is worth a look among all that the apps have contacted.

use std::fs;

use doorman::{
    Action, Connection, Dismissed, Hostname, LoggedConnection, Options, Purpose, Rules, Tallies, Warning, WarningKind,
    command_line, error_of_system, warnings_text,
};

const WEATHER: &str = "/Applications/Weather.app/Contents/MacOS/Weather";
const FIREFOX: &str = "/Applications/Firefox.app/Contents/MacOS/firefox";
const CLAUDE: &str = "/Applications/Claude.app/Contents/MacOS/Claude";

/// A line of the log: when, what happened, the app, the host or an address, and who has signed the app.
fn line(start: &str, action: &str, app: &str, host: &str, signer: &str, list: &str) -> LoggedConnection {
    let (host, address) = if host.parse::<std::net::IpAddr>().is_ok() { ("-", host) } else { (host, "192.0.2.7") };
    let line = format!("{start}|1|{action}|{app}|-|{host}|{address}:443|-|5|5|{signer}|{list}");
    line.replace('|', "\t").parse().unwrap()
}

/// On 22 December. What a list has blocked is still blocked.
fn warnings(log: &[LoggedConnection]) -> Vec<Warning> {
    let is_blocked =
        |host: &Option<Hostname>| log.iter().any(|line| line.action == Action::Block && line.host == *host);
    let are_blocked = |all: &[Connection]| all.iter().map(|connection| is_blocked(&connection.host)).collect();
    let contacts = Tallies::of(log.to_vec()).contacts(&"allow * *\n".parse::<Rules>().unwrap(), are_blocked);
    Warning::all(&contacts, "2026-12-22".parse().unwrap())
}

fn rule_for(warning: &Warning) -> Option<String> {
    warning.rule().map(|rule| rule.to_string())
}

fn kinds(log: &[LoggedConnection]) -> Vec<(WarningKind, String)> {
    warnings(log).iter().map(|warning| (warning.kind, warning.title())).collect()
}

const MAKER: &str = "Mozilla Corporation (43AQ936H96)";
const UNSIGNED: &str = "unverified (unsigned)";
const AD_HOC: &str = "unverified (ad hoc)";
const QUIT: &str = "unverified (quit)";

/// In a browser too, because that is where people enter their password.
#[test]
fn a_name_that_imitates_a_well_known_site_comes_first() {
    let ads = Purpose::Ads.lists()[0].address;
    let log = [
        line("2026-12-22 08:00:00", "block", CLAUDE, "s-cdn.anthropic.com", "Anthropic PBC (Q6L2SF6YDW)", ads),
        line("2026-12-22 09:00:00", "allow", FIREFOX, "www.paypa1.com", MAKER, "-"),
        line("2026-12-22 09:00:00", "allow", FIREFOX, "www.paypal.com", MAKER, "-"),
    ];
    let expected = [
        (WarningKind::Imitation, "Firefox → www.paypa1.com".to_string()),
        (WarningKind::Mistake, "Claude → s-cdn.anthropic.com".to_string()),
    ];
    assert_eq!(kinds(&log), expected);
    let warnings = warnings(&log);
    let [imitation, mistake] = &warnings[..] else { panic!("{warnings:?}") };
    assert!(imitation.text.contains("looks like paypal.com, but it is another address"), "{}", imitation.text);
    assert_eq!((rule_for(imitation).as_deref(), rule_for(mistake)), (Some("block * *.paypa1.com"), None));
}

/// Lists block it on purpose.
#[test]
fn a_blocked_host_for_telemetry_is_no_mistake() {
    let ads = Purpose::Ads.lists()[0].address;
    let edge = "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge";
    let blocked =
        |host: &str| line("2026-12-22 08:00:00", "block", edge, host, "Microsoft Corporation (UBF8T346G9)", ads);
    assert_eq!(kinds(&[blocked("telem-edge.smartscreen.microsoft.com")]), []);
    let title = "Microsoft Edge → nav-edge.smartscreen.microsoft.com".to_string();
    assert_eq!(kinds(&[blocked("nav-edge.smartscreen.microsoft.com")]), [(WarningKind::Mistake, title)]);
}

/// A page can lead a browser there, and Doorman has stopped it.
#[test]
fn an_app_that_wants_to_reach_criminals_is_worth_a_look() {
    let scams = Purpose::Scams.lists()[0].address;
    let blocked = |app: &str, signer: &str| line("2026-12-22 09:00:00", "block", app, "evil.example", signer, scams);
    assert_eq!(kinds(&[blocked(CLAUDE, "Apple")]), [(WarningKind::Scam, "Claude → evil.example".to_string())]);
    assert_eq!(kinds(&[blocked(FIREFOX, MAKER)]), []);
}

/// Installers use a folder with another name each time, so these come together too. Otherwise nobody could dismiss them.
#[test]
fn temporary_programs_come_together() {
    let run = |app: &str| line("2026-12-22 09:00:00", "allow", app, "a.example", UNSIGNED, "-");
    let first = run("/private/var/folders/kl/lhh6k5f5/T/provjobd1317217882");
    let one = warnings(std::slice::from_ref(&first));
    assert_eq!(one[0].title(), "Temporary programs");
    assert!(
        one[0].text.starts_with("A folder for temporary files has provjobd1317217882, whose publisher is unverified.")
    );
    let more = warnings(&[first, run("/private/var/folders/kl/lhh6k5f5/T/AppTranslocation/updater")]);
    assert_eq!((more.len(), more[0].key()), (1, one[0].key()), "the same to dismiss");
    assert!(
        more[0].text.contains("2 programs without a verified publisher: provjobd1317217882 and updater."),
        "{}",
        more[0].text
    );
    assert_eq!(rule_for(&one[0]), None);
}

/// Most programs of Homebrew have no signature, so they get one line. Leaving them out would hide a bad one.
#[test]
fn apps_without_a_verified_publisher_are_worth_a_look_once() {
    let allow = |app: &str, host: &str, signer: &str| line("2026-12-22 09:00:00", "allow", app, host, signer, "-");
    let log = [
        allow(WEATHER, "a.example", UNSIGNED),
        allow(WEATHER, "b.example", UNSIGNED),
        allow("/opt/homebrew/Cellar/node/22.1.0/bin/node", "a.example", AD_HOC),
        allow("/opt/homebrew/Cellar/git/2.52.0/bin/git", "a.example", UNSIGNED),
        allow(FIREFOX, "a.example", MAKER),
    ];
    let expected =
        [(WarningKind::Unverified, "Weather".to_string()), (WarningKind::Unverified, "Homebrew".to_string())];
    assert_eq!(kinds(&log), expected);
    let warnings = warnings(&log);
    let text = "Homebrew has installed 2 programs without a verified publisher: git and node. That is usual there.";
    assert!(warnings[1].text.starts_with(text), "{}", warnings[1].text);
    let rules: Vec<_> = warnings.iter().map(rule_for).collect();
    assert_eq!(rules, [Some("block /Applications/Weather.app *".to_string()), None]);
    let imitation = kinds(&[allow("/opt/homebrew/Cellar/curl/8.19.0/bin/curl", "www.paypa1.com", UNSIGNED)]);
    assert_eq!(
        imitation[0],
        (WarningKind::Imitation, "curl → www.paypa1.com".to_string()),
        "that is about one program"
    );
}

/// These are different reasons to act. The second beta said “nobody has signed this app” for all of them, and for a check that
/// macOS couldn't finish.
#[test]
fn a_warning_claims_only_what_macos_has_confirmed() {
    let checks = |results: &[&str]| {
        let line = |(hour, signer): (usize, &&str)| {
            line(&format!("2026-12-22 {hour:02}:00:00"), "allow", WEATHER, "a.example", signer, "-")
        };
        let log: Vec<_> = results.iter().enumerate().map(line).collect();
        warnings(&log).first().map(|warning| warning.text.clone())
    };
    for (signer, text) in [
        (UNSIGNED, "This app has no signature, so nobody can say who made it."),
        (AD_HOC, "This app has only an ad hoc signature, so its publisher is unverified."),
        ("unverified (certificate)", "Somebody has signed this app with a certificate that "),
        (
            "unverified (invalid program -67061)",
            &format!("The signature of this app is invalid ({}).", error_of_system(-67061)),
        ),
    ] {
        assert!(checks(&[signer]).unwrap().starts_with(text), "{signer}: {:?}", checks(&[signer]));
        assert_eq!(checks(&[signer, MAKER]), None, "macOS has confirmed it since");
        assert!(checks(&[MAKER, signer]).is_some() && checks(&[signer, QUIT]).is_some(), "{signer}");
    }
    for no_answer in [QUIT, "unverified (unavailable file -67068)", "nobody"] {
        assert_eq!((checks(&[no_answer]), checks(&[MAKER, no_answer])), (None, None), "{no_answer}");
    }

    let broken = "unverified (invalid program -67061)";
    let homebrew = "/opt/homebrew/Cellar/git/2.52.0/bin/git";
    let log = [
        line("2026-12-22 09:00:00", "allow", WEATHER, "a.example", UNSIGNED, "-"),
        line("2026-12-22 08:00:00", "allow", homebrew, "a.example", broken, "-"),
    ];
    let first = &warnings(&log)[0];
    assert_eq!((first.title().as_str(), rule_for(first)), ("git", Some(format!("block {homebrew} *"))), "never usual");
}

/// Doorman has to know an app for a week first, and an app that does this all the time isn't unusual. Neither are Apple's
/// own apps, such as FaceTime.
#[test]
fn the_first_address_without_a_name_is_unusual() {
    let by = |signer: &'static str| {
        move |start: &str, host: &str| line(&format!("{start} 09:00:00"), "allow", CLAUDE, host, signer, "-")
    };
    let (to, apple) = (by("Anthropic PBC (Q6L2SF6YDW)"), by("Apple"));
    assert_eq!(kinds(&[apple("2026-12-10", "claude.ai"), apple("2026-12-21", "203.0.113.9")]), []);
    let old = to("2026-12-10", "claude.ai");
    let first = kinds(&[old.clone(), to("2026-12-21", "203.0.113.9"), to("2026-12-22", "203.0.113.10")]);
    assert_eq!(first, [(WarningKind::Unusual, "Claude → 203.0.113.9".to_string())]);
    assert_eq!(kinds(&[to("2026-12-20", "claude.ai"), to("2026-12-21", "203.0.113.9")]), [], "it is too new");
    assert_eq!(kinds(&[to("2026-12-10", "203.0.113.1"), to("2026-12-21", "203.0.113.9")]), [], "it does that often");
    assert_eq!(kinds(&[old.clone(), to("2026-12-21", "192.168.1.7")]), [], "that is at home");
    let call = to("2026-12-21", "203.0.113.9");
    assert_eq!(kinds(&[old, LoggedConnection { is_call: true, ..call }]), [], "every call has another server");
}

#[test]
fn a_warning_stays_away_once_someone_has_dismissed_it() {
    let folder = std::env::temp_dir().join(format!("doorman-dismissed-{}", std::process::id()));
    let dismissed = Dismissed::new(&folder);
    let log = [line("2026-12-22 09:00:00", "allow", WEATHER, "www.paypa1.com", UNSIGNED, "-")];
    let left = || dismissed.leave_out(warnings(&log)).iter().map(|warning| warning.kind).collect::<Vec<_>>();
    assert_eq!(left(), [WarningKind::Imitation, WarningKind::Unverified]);
    dismissed.add(&warnings(&log)[0].key()).unwrap();
    assert_eq!(left(), [WarningKind::Unverified], "the other one is about something else");
    let text = fs::read_to_string(folder.join("dismissed")).unwrap();
    assert!(!text.contains("paypa1"), "every program of the user can read it: {text}");
    dismissed.forget().unwrap();
    assert_eq!(left().len(), 2);
    fs::remove_dir_all(folder).unwrap();
}

/// For Terminal, with commands that someone can paste there.
#[test]
fn the_text_says_what_to_do() {
    let ads = Purpose::Ads.lists()[0].address;
    let log = [
        line("2026-12-22 08:00:00", "block", CLAUDE, "s-cdn.anthropic.com", "Anthropic PBC (Q6L2SF6YDW)", ads),
        line("2026-12-22 09:00:00", "allow", FIREFOX, "www.paypa1.com", MAKER, "-"),
    ];
    let text = warnings_text(&warnings(&log));
    let commands = [
        "doorman block '*' '*.paypa1.com'",
        "doorman explain /Applications/Claude.app s-cdn.anthropic.com",
        "doorman dismiss /Applications/Claude.app s-cdn.anthropic.com",
    ];
    for command in commands {
        assert!(text.contains(command), "{command}: {text}");
        let words = command_line::split(command.strip_prefix("doorman ").unwrap()).unwrap();
        assert!(Options::parse(&words).is_ok(), "{command}");
    }
    assert_eq!(warnings_text(&[]), "Nothing is worth a look right now.\n");
}
