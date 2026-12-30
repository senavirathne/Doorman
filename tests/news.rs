//! What Doorman tells people while they do something else.

use doorman::{BlockedApps, News, Notice, Paused, Profiles, WarningKind};

#[test]
fn many_apps_make_one_sentence() {
    let title = |apps: &[&str]| BlockedApps(apps.iter().map(|app| app.parse().unwrap()).collect()).title();
    let [dropbox, mail, curl, zoom] =
        ["/Applications/Dropbox.app", "/System/Applications/Mail.app", "/usr/bin/curl", "/Applications/zoom.us.app"];
    assert_eq!(title(&[dropbox]), "Dropbox can’t connect");
    assert_eq!(title(&[dropbox, mail]), "Dropbox and Mail can’t connect");
    assert_eq!(title(&[dropbox, mail, curl]), "Dropbox, Mail and 1 more can’t connect");
    assert_eq!(title(&[dropbox, mail, curl, zoom]), "Dropbox, Mail and 2 more can’t connect");
    let text = BlockedApps(vec![dropbox.parse().unwrap()]).text(&"Travel".parse().unwrap());
    assert_eq!(text, "It isn’t on the list of the profile Travel. Click to put it there.");
}

#[test]
fn a_pause_says_what_and_until_when() {
    let paused = |line: &str| line.parse::<Paused>().unwrap();
    let chat = paused("/Applications/My Chat.app media*.example.net until 2026-12-23 15:30");
    assert_eq!(chat.title(), "My Chat is blocked at media*.example.net until 15:30");
    assert!(chat.text().contains("faster than its limit"));
    assert!("/usr/bin/curl example.com".parse::<Paused>().is_err(), "without an end");
}

/// Otherwise nobody would know why an app can't connect any more.
#[test]
fn says_when_a_scheduled_profile_begins_and_ends() {
    let now = "2026-12-21 09:00:00".parse().unwrap();
    for (line, title, text) in [
        (
            "until 2026-12-21 17:00:00 Work",
            "The profile Work is in use now",
            "Until 17:00, as someone has scheduled it.",
        ),
        ("always Work", "The profile Work is in use now", "Someone has scheduled it."),
        ("again Default", "The profile Default is in use again", "The scheduled time is over."),
        (
            "until 2026-12-21 17:00:00 Off",
            "Doorman is off now",
            "Until 17:00, as someone has scheduled it. Every app can connect.",
        ),
        ("again Off", "Doorman is off again", "The scheduled time is over. Every app can connect."),
        (
            "until 2026-12-22 00:00:00 Work",
            "The profile Work is in use now",
            "Until 24:00, as someone has scheduled it.",
        ),
        (
            "until 2026-12-25 00:00:00 Work",
            "The profile Work is in use now",
            "Until 24 December 24:00, as someone has scheduled it.",
        ),
    ] {
        let line = format!("scheduled {line}");
        let Ok(News::Scheduled(switch)) = line.parse() else { panic!("{line}") };
        assert_eq!((switch.title().as_str(), switch.text(now)), (title, format!("{text} Click to see the schedule.")));
        assert_eq!(News::Scheduled(switch).to_string(), line);
    }
}

/// Because apps can use as much as they want again.
#[test]
fn says_that_a_limit_has_ended() {
    let line = "limit-ended 640000000 1 GB from 2026-12-23 14:05 until 2026-12-24 14:05";
    let Ok(News::LimitEnded(ended)) = line.parse() else { panic!("{line}") };
    assert_eq!(ended.title(), "The data limit of 1 GB has ended");
    assert_eq!(ended.text(), "Apps have used 640.0 MB of it. Now there is no limit any more.");
    assert_eq!(News::LimitEnded(ended).to_string(), line);
    let of_site = line.replace("limit-ended ", "limit-ended site:youtube.com ");
    let Ok(News::LimitEnded(ended)) = of_site.parse() else { panic!("{of_site}") };
    assert_eq!(News::LimitEnded(ended.clone()).to_string(), of_site);
    assert_eq!(ended.title(), "The data limit of 1 GB for YouTube has ended");
    let of_app = line.replace("limit-ended ", "limit-ended /Applications/Google Chrome.app * ");
    let Ok(News::LimitEnded(of_app)) = of_app.parse() else { panic!("{of_app}") };
    assert_eq!(of_app.title(), "The data limit of 1 GB for Google Chrome has ended");
    // Some apps have the name of a site.
    for (part, name) in [("/Applications/Dropbox.app *", "Dropbox app"), ("site:dropbox.com", "Dropbox")] {
        let Ok(News::LimitEnded(ended)) = line.replace("ended ", &format!("ended {part} ")).parse() else {
            panic!("{part}")
        };
        assert_eq!(ended.title(), format!("The data limit of 1 GB for {name} has ended"));
    }
    assert_eq!(ended.text(), "It has used 640.0 MB of it. Now it has no limit any more.");
}

/// A click on a notification leads to what it is about.
#[test]
fn a_notification_leads_to_its_page() {
    let profiles = Profiles::new("/no/such/doorman.rules"); // then there is one with the name Default
    let now = "2026-12-21 09:00:00".parse().unwrap();
    let notice = |line: &str| line.parse::<News>().unwrap().notice(&profiles, now);
    for (line, address, title) in [
        ("/Applications/My Chat.app", "?app=%2FApplications%2FMy+Chat.app#clicked", "My Chat can’t connect"),
        (
            "paused /usr/bin/curl example.com until 2026-12-23 15:30",
            "?app=%2Fusr%2Fbin%2Fcurl#clicked",
            "curl is blocked at example.com until 15:30",
        ),
        ("paused * example.com until 2026-12-23 15:30", "?", "Every app is blocked at example.com until 15:30"),
        ("again Default", "?schedule", "The profile Default is in use again"),
        (
            "limit-ended 640000000 1 GB from 2026-12-23 14:05 until 2026-12-24 14:05",
            "?",
            "The data limit of 1 GB has ended",
        ),
        (
            "by-ai 1 2026-12-22 14:05:00\tDefault\tslow /usr/bin/curl * to 1.1 Mbit/s\t/opt/claude",
            "?terminal#changes",
            "claude has restricted curl",
        ),
    ] {
        let line = if line.starts_with("again") { format!("scheduled {line}") } else { line.to_string() };
        let Notice { address: leads_to, title: shown, .. } = notice(&line).unwrap();
        assert_eq!((leads_to.as_str(), shown.as_str()), (address, title), "{line}");
    }
    assert!(notice("/usr/bin/curl").unwrap().text.contains("the profile Default"));
    assert_eq!(notice("on"), None, "only the icon shows it");
}

/// Such as a page in a browser that wants to look like another one.
#[test]
fn a_warning_is_news() {
    let line = "warning imitation\t/Applications/Firefox.app\twww.paypa1.com\tThis looks like paypal.com.";
    let Ok(News::Warning(warning)) = line.parse() else { panic!("{line}") };
    assert_eq!((warning.kind, warning.title().as_str()), (WarningKind::Imitation, "Firefox → www.paypa1.com"));
    assert_eq!(warning.text, "This looks like paypal.com.");
    assert_eq!(News::Warning(warning).to_string(), line);
    assert!("warning strange\t/usr/bin/curl\ta.example\t".parse::<News>().is_err());
}

#[test]
fn says_what_an_ai_has_changed() {
    let line =
        "by-ai 3 2026-12-22 14:05:00\tDefault\tslow /Applications/WhatsApp.app * to 1.1 Mbit/s\t/bin/zsh < /opt/claude";
    let Ok(News::ByAi(changes)) = line.parse() else { panic!("{line}") };
    assert_eq!(changes.title(), "claude has restricted WhatsApp");
    let text = "WhatsApp gets at most 1.1 Mbit/s, and there are 2 other changes. Click to see this or take it back.";
    assert_eq!(changes.text(), text);
    assert_eq!(News::ByAi(changes).to_string(), line);
}

#[test]
fn it_is_one_line_with_tabs() {
    let line = "/Applications/Dropbox.app\t/System/Applications/Mail.app";
    let apps: BlockedApps = line.parse().unwrap();
    assert_eq!((apps.0.len(), apps.to_string().as_str()), (2, line));
    assert!("Dropbox".parse::<BlockedApps>().is_err() && "".parse::<BlockedApps>().is_err());
    let paused = "paused /usr/bin/curl example.com until 2026-12-23 15:30";
    for news in [line, paused, "on", "off"] {
        assert_eq!(news.parse::<News>().unwrap().to_string(), news);
    }
    assert_eq!(["on", "off"].map(|state| state.parse()), [Ok(News::Switched(true)), Ok(News::Switched(false))]);
    assert!(matches!(line.parse(), Ok(News::Blocked(_))) && matches!(paused.parse(), Ok(News::Paused(_))));
}
