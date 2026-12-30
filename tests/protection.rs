//! How much Doorman can do, and how it tells people when that gets less.

use doorman::{Activity, News, Notice, Obstacle, Profiles, Protection};

const EACH: [(&str, Protection); 5] = [
    ("everything", Protection::Everything),
    ("only-apps unknown", Protection::OnlyApps(Obstacle::Unknown)),
    ("only-apps sharing", Protection::OnlyApps(Obstacle::Sharing)),
    ("nothing sharing", Protection::Nothing(Obstacle::Sharing)),
    ("nothing unknown", Protection::Nothing(Obstacle::Unknown)),
];

fn of_program(name: &str) -> Protection {
    Protection::OnlyApps(Obstacle::Program(name.to_string()))
}

#[test]
fn it_is_one_line() {
    for (line, protection) in EACH {
        assert_eq!((line.parse(), protection.to_string().as_str()), (Ok(protection), line));
    }
    let line = "only-apps program Mullvad VPN";
    assert_eq!((line.parse(), of_program("Mullvad VPN").to_string().as_str()), (Ok(of_program("Mullvad VPN")), line));
    // The name comes from another program, so it could have anything in it.
    let odd = of_program("Two\nlines\tand more");
    assert_eq!(odd.to_string(), "only-apps program Two lines and more");
    for line in ["", "only-apps", "only-apps something", "nothing program", "all"] {
        assert!(line.parse::<Protection>().is_err(), "{line}");
    }
}

/// So every page can show it, as long as it lasts.
#[test]
fn the_firewall_tells_it_with_the_activity() {
    let activity = Activity { protection: of_program("WireGuard"), ..Activity::default() };
    assert_eq!(activity.to_string(), "protection only-apps program WireGuard\n");
    assert_eq!(activity.to_string().parse(), Ok(activity));
    assert_eq!(Activity::default().to_string(), "", "nothing to say");
    assert_eq!("".parse::<Activity>().unwrap().protection, Protection::Everything);
}

/// Nobody has decided that, so people get to know it at once, and also when it is over.
#[test]
fn a_notification_says_when_it_changes() {
    let profiles = Profiles::new("/no/such/doorman.rules");
    let now = "2026-12-30 17:00:00".parse().unwrap();
    let notice = |protection: Protection| {
        let line = News::Protection(protection).to_string();
        line.parse::<News>().unwrap().notice(&profiles, now).unwrap()
    };
    let Notice { address, title, text } = notice(of_program("Mullvad VPN"));
    assert_eq!((address.as_str(), title.as_str()), ("?", "Doorman can only block apps now"));
    assert_eq!(
        text,
        "Mullvad VPN keeps apps from Doorman. So your rules for sites, speeds and data don’t work until you restart \
         the PC. Then both work together."
    );
    assert_eq!(
        notice(Protection::OnlyApps(Obstacle::Sharing)).text,
        "This PC shares its internet connection. So your rules for sites, speeds and data don’t work until you turn \
         that off."
    );
    assert_eq!(
        notice(Protection::OnlyApps(Obstacle::Unknown)).text,
        "Something keeps apps from Doorman. So your rules for sites, speeds and data don’t work until that ends."
    );
    let nothing = notice(Protection::Nothing(Obstacle::Program("WireGuard".to_string())));
    assert_eq!(nothing.title, "No app can connect now");
    assert_eq!(
        nothing.text,
        "WireGuard keeps apps from Doorman, and strict mode lets nothing past it. Restart the PC, and both work \
         together."
    );
    let again = notice(Protection::Everything);
    assert_eq!((again.title.as_str(), again.text.as_str()), ("Doorman works fully again", "All your rules apply."));
}
