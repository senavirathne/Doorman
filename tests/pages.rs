//! The pages of the advanced mode. The tests click links and fill in forms, and the real command does the work.

mod fake_desktop;

use std::fs;

use doorman::{
    AiChanges, Blocklist, BlocklistStatus, Countries, Filter, GUIDE, HELP, LIST_FORMAT, LogLimit, LoggedConnection,
    Moment, OS, OWN_PAGES, Options, OwnList, PC, Period, Prompt, Purpose, RELEASES, Rules, Settings, Snapshot,
    TASKBAR_SETTINGS, VERSION, Wanted, Warning, WarningKind, command_line, csv, error_of_system, for_this_system,
    question_for_ai, summarize,
};

use fake_desktop::{FakeDesktop, choice, from, link, open, state, tag, texts};

#[test]
fn a_switch_blocks_an_app_in_a_block_list() {
    let mac = FakeDesktop::new("block", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "curl"), "true");
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("false", "allow * *\nblock /usr/bin/curl *\n"));
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("true", "allow * *\n"));
    assert_eq!(mac.questions.borrow()[0], "block curl (/usr/bin/curl) everywhere");
}

/// The fields for single columns are in the table, and their form is before it. A browser ignores a field without a form.
#[test]
fn a_search_in_one_column_keeps_the_others_and_the_rest() {
    let mac = FakeDesktop::new("columns", "allow * *\n", &[]);
    let page = mac.open("doorman://window/?connections&days=7&regex=yes&search=curl&in-site=example");
    let form = page.split_once("<form id=\"columns\"").and_then(|(_, rest)| rest.split_once("</form>")).unwrap().0;
    for (name, value) in [("connections", ""), ("days", "7"), ("regex", "yes"), ("search", "curl")] {
        assert!(form.contains(&format!("name=\"{name}\" value=\"{value}\"")), "{name}: {form}");
    }
    assert!(!form.contains("in-"), "the fields in the table have these: {form}");
    assert_eq!(page.matches(" form=\"columns\"").count(), 8, "one for each column");
    assert!(page.contains("name=\"in-site\" value=\"example\""), "{page}");
    assert!(!mac.open("doorman://window/?connections").contains("id=\"columns\""), "only with patterns");
}

#[test]
fn a_page_says_which_version_this_is() {
    let mac = FakeDesktop::new("about", "allow * *\n", &[]);
    fs::write(mac.folder.join("doorman.installed"), "2026-12-22 23:10:05 0.3.0\n2026-12-25 18:20:30 0.7.3\n").unwrap();
    let page = mac.click(&mac.open("doorman://window/"), "About");
    let words = texts(&page).join("|");
    let facts = format!("|Version|{VERSION}|Installed|2026-12-22 23:10|Updated|2026-12-25 18:20|This {PC}|{OS}");
    assert!(words.contains(&facts) && words.contains("|License|MIT|"), "{words}");
    assert!(words.contains("Permission is hereby granted, free of charge") && page.contains("<nav"), "{page}");
    assert_eq!(link(&page, "Other licenses…").as_deref(), Some("web?licenses"));
    for (label, address) in [("Guide ↗", GUIDE), ("What’s new ↗", RELEASES)] {
        let link = link(&page, label).unwrap();
        let (key, page) = form_urlencoded::parse(link.strip_prefix("web?").unwrap().as_bytes()).next().unwrap();
        assert_eq!((&*key, &*page), ("page", address), "{label}");
        assert!(OWN_PAGES.contains(&address));
    }
}

/// They see all of it first. Then they choose how to send it.
#[test]
fn people_can_report_a_problem() {
    let recent = "block /Applications/Chat.app/Contents/MacOS/Chat chat.example.com:443";
    let mac = FakeDesktop::new("report", "allow * *\n", &[recent, "allow /usr/libexec/trustd ocsp.apple.com:443"]);
    let page = mac.click(&mac.click(&mac.open("doorman://window/"), "About"), "Report a problem");
    assert!(page.contains("<h1>Report a problem</h1>") && page.contains("<nav") && !page.contains("<pre"), "{page}");
    assert!(link(&page, "On GitHub ↗").is_none(), "there is nothing to send yet");
    let apps = "<option value=\"\">No app</option><option value=\"/Applications/Chat.app\">Chat</option></select>";
    assert!(page.contains(apps), "macOS has many programs that nobody knows: {page}");

    let page = mac.open("doorman://window/?report=It+doesn%27t%0D%0Awork.&app=");
    assert!(page.contains("<pre class=\"report\">output of report It doesn't\nwork.</pre>"), "{page}");
    assert!(page.contains("It doesn't\nwork.</textarea>"), "someone can go on writing: {page}");
    let sent = texts(&mac.click(&page, "On GitHub ↗"));
    assert!(sent.contains(&"output of report It doesn't\nwork. to github".into()), "{sent:?}");
    mac.click(&page, "Copy");
    assert_eq!(*mac.copied.borrow(), "output of report It doesn't\nwork.");

    let page = mac.open("doorman://window/?report=It+rings&app=/Applications/Chat.app");
    assert!(
        page.contains("<pre class=\"report\">output of report It rings for /Applications/Chat.app</pre>"),
        "{page}"
    );
    let sent = texts(&mac.click(&page, "By mail ↗"));
    assert!(sent.contains(&"output of report It rings for /Applications/Chat.app to mail".into()), "{sent:?}");
}

/// An open window loads its page again and again. That must not repeat what someone has done.
#[test]
fn every_page_says_how_to_load_it_again() {
    let mac = FakeDesktop::new("again", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    mac.open("doorman://window/?add=Travel&kind=allow-list");
    mac.open("doorman://window/?add=Work&kind=ask");
    for (address, again) in [
        ("", "?"),
        ("?new", "?new"),
        ("?off&use", "?off"),
        ("?profile=Travel&use", "?profile=Travel"),
        ("?profile=Default&app=%2Fusr%2Fbin%2Fcurl&to=*&set=block", "?profile=Default&app=%2Fusr%2Fbin%2Fcurl"),
        ("?profile=Default&app=%2Fusr%2Fbin%2Fcurl&limit#limits", "?profile=Default&app=%2Fusr%2Fbin%2Fcurl&limit="),
        ("?profile=Default&suggest&app=&to=a.com#downloads", "?profile=Default&app=&suggest=&to=a.com"),
        ("?profile=Default&amount=1&unit=GB&period=day&app=*&site=", "?profile=Default&app=*"),
        ("?profile=Default&rules&unrule=block+%2Fusr%2Fbin%2Fcurl+*", "?profile=Default&rules="),
        ("?profile=Work&remove", "?"),
        ("?data=month", "?data=month"),
        ("?connections&days=7&search=curl&do=copy", "?connections=&days=7&search=curl"),
        ("?blocklists&add-list=Gambling", "?blocklists"),
        ("?streaming&reset", "?streaming"),
        ("?terminal&copy", "?terminal"),
        ("?terminal&prompt=blocked", "?terminal"),
        ("?settings&speeds=MB%2Fs", "?settings"),
        ("?menu&app=%2Fusr%2Fbin%2Fcurl&to=*&set=block", "?menu"),
    ] {
        let page = mac.open(&format!("doorman://window/{address}"));
        let live = page.split_once(" data-live=\"").and_then(|(_, rest)| rest.split_once('"')).map(|(live, _)| live);
        assert_eq!(live.map(|live| live.replace("&amp;", "&")).as_deref(), Some(again), "{address}: {page}");
        let questions = mac.questions.borrow().len();
        let same = mac.open(&format!("doorman://window/{again}"));
        assert_eq!(mac.questions.borrow().len(), questions, "{again} asks for something");
        let heading = |page: &str| page.split_once("<h1>").map(|(_, rest)| rest.split('<').next().unwrap().to_string());
        assert_eq!(heading(&same), heading(&page), "{address}");
    }
}

#[test]
fn a_switch_allows_an_app_in_an_allow_list() {
    let mac = FakeDesktop::new("allow", "block * *\n", &["block /Applications/Mail.app example.com:443"]);
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "Mail"), "false");
    let page = mac.click(&page, "Mail");
    assert_eq!(
        (state(&page, "Mail"), mac.current_rules().as_str()),
        ("true", "block * *\nallow /Applications/Mail.app *\n")
    );
    mac.click(&page, "Mail");
    assert_eq!(mac.current_rules(), "block * *\n");
}

/// Without a rule for everything, an app is neither allowed nor blocked.
/// On these pages, it stands in a corner, wherever someone has scrolled to.
#[test]
fn a_page_says_that_nothing_has_changed() {
    let mac = FakeDesktop::new("cancelled", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    let said = |page: &str| page.split_once("role=\"status\"").unwrap().1.split_once("</p>").unwrap().0.to_string();
    let page = mac.open("doorman://window/");
    assert_eq!(said(&page), ">", "there is a place for it: {page}");
    mac.cancels.set(true);
    let page = mac.click(&page, "curl");
    assert!(said(&page).ends_with(">Cancelled. Nothing has changed.") && state(&page, "curl") == "true", "{page}");
    mac.cancels.set(false);
    let page = mac.click(&page, "curl");
    assert!(said(&page).ends_with(">Done.") && state(&page, "curl") == "false", "{page}");
}

#[test]
fn an_app_can_go_back_to_being_asked_about() {
    let mac = FakeDesktop::new("ask", "", &["allow /usr/bin/curl example.com:443"]);
    let page = mac.open("doorman://window/");
    assert!(tag(&page, "curl").is_none() && choice(&page, "curl") == "Ask", "that is neither on nor off: {page}");
    let page = mac.open("doorman://window/?profile=Default&app=%2Fusr%2Fbin%2Fcurl&to=*&set=allow");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("true", "allow /usr/bin/curl *\n"));
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("false", "block /usr/bin/curl *\n"));
    let page = mac.click(&page, "Ask again about curl");
    assert_eq!((choice(&page, "curl"), mac.current_rules().as_str()), ("Ask", ""));
}

#[test]
fn an_app_can_be_blocked_for_one_host_only() {
    let recent = ["allow /usr/bin/curl example.com:443", "allow /usr/bin/curl x.ads.com:443"];
    let mac = FakeDesktop::new("host", "allow * *\nblock * *.ads.com\n", &recent);
    let page = mac.open("doorman://window/");
    assert_eq!((state(&page, "curl to example.com"), state(&page, "curl to x.ads.com")), ("true", "false"));
    assert_eq!(state(&page, "Every app to *.ads.com"), "false");
    let page = mac.click(&page, "curl to example.com");
    assert_eq!((state(&page, "curl"), state(&page, "curl to example.com")), ("true", "false"));
    assert!(mac.current_rules().ends_with("\nblock /usr/bin/curl example.com\n"));
    mac.click(&page, "curl to example.com");
    assert_eq!(mac.current_rules(), "allow * *\nblock * *.ads.com\n");
}

#[test]
fn adds_a_profile_uses_it_and_removes_it() {
    let mac = FakeDesktop::new("profiles", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    let form = mac.click(&mac.open("doorman://window/"), "New profile");
    assert!(form.contains("name=\"add\"") && form.contains("value=\"allow-list\""), "{form}");

    let page = mac.open("doorman://window/?add=Zug+nach+Z%C3%BCrich&kind=allow-list");
    assert!(page.contains("<h1>Zug nach Zürich</h1>"), "{page}");
    assert_eq!(state(&page, "curl"), "false");
    assert_eq!(mac.current_rules(), "allow * *\n", "it isn't in use yet");
    let page = mac.click(&page, "curl");
    assert!(mac.rules("Zug nach Zürich").ends_with("\nallow /usr/bin/curl *\n"));

    let page = mac.click(&page, "Use this profile");
    assert!(mac.current_rules().contains("\nblock * *\n"));
    assert!(link(&page, "Use this profile").is_none() && link(&page, "Remove this profile").is_none());

    let page = mac.click(&page, "Default");
    let page = mac.click(&page, "Use this profile");
    let page = mac.click(&page, "Zug nach Zürich");
    let page = mac.click(&page, "Remove this profile");
    assert!(page.contains("<h1>Default</h1>") && link(&page, "Zug nach Zürich").is_none());
}

/// On Windows, a VPN or a hotspot can keep the connections of apps from Doorman.
#[test]
fn says_when_doorman_can_do_less() {
    let line = "protection only-apps program Mullvad VPN";
    let note = "Doorman can only block apps now Mullvad VPN keeps apps from Doorman.";
    let advanced = FakeDesktop::new("less", "allow * *", &[line]);
    let simple = FakeDesktop::simple("less-simple", "allow * *", &[line]);
    for (mac, address) in [&advanced, &simple].iter().flat_map(|mac| ["", "?menu"].map(|address| (mac, address))) {
        let page = texts(&mac.open(&format!("doorman://window/{address}"))).join(" ");
        assert!(page.contains(note), "{address}: {page}");
    }
    let off = texts(&advanced.click(&advanced.open("doorman://window/?menu"), "Off")).join(" ");
    assert!(off.contains("Doorman is off") && !off.contains("only block"), "nobody expects more then: {off}");
    let complete = FakeDesktop::new("all", "allow * *", &[]);
    assert!(!complete.open("doorman://window/").contains("only block"));
}

/// Windows puts each new icon where nobody sees it. Then nobody sees either whether Doorman works.
#[test]
fn the_window_says_how_to_show_a_hidden_icon() {
    const TIP: &str = "Windows hides Doorman’s door";
    let pcs = [FakeDesktop::new("icon", "allow * *", &[]), FakeDesktop::simple("icon-simple", "allow * *", &[])];
    for mut pc in pcs {
        assert!(!pc.open("doorman://window/").contains(TIP));
        pc.hides_icon = true;
        let page = pc.open("doorman://window/");
        assert!(page.contains(TIP) && !pc.open("doorman://window/?menu").contains(TIP), "{page}");
        let settings = link(&page, "Open the settings").unwrap();
        assert_eq!(Wanted::by(&settings), Wanted::Web(TASKBAR_SETTINGS));
        assert!(!pc.click(&page, "Leave it there").contains(TIP));
        assert!(!pc.open("doorman://window/").contains(TIP), "it doesn't come back");
    }
}

/// People who know what they do can choose it. In the simple mode, only those see it who have.
#[test]
fn strict_mode_is_a_switch_on_windows() {
    let (advanced, simple) =
        (FakeDesktop::new("strict", "allow * *", &[]), FakeDesktop::simple("strict-simple", "allow * *", &[]));
    let page = advanced.open("doorman://window/?settings");
    assert_eq!(
        (page.contains("Strict mode"), simple.open("doorman://window/?settings").contains("Strict mode")),
        (cfg!(windows), false)
    );
    if cfg!(windows) {
        assert_eq!(state(&page, "Strict mode"), "false");
        let page = advanced.click(&page, "Strict mode");
        assert_eq!(state(&page, "Strict mode"), "true");
        assert!(advanced.questions.borrow()[0].starts_with("turn strict mode on"));
        assert_eq!(state(&advanced.click(&page, "Strict mode"), "Strict mode"), "false");
        simple.open("doorman://window/?settings&strict=on");
        assert_eq!(state(&simple.open("doorman://window/?settings"), "Strict mode"), "true");
    }
}

/// The texts are written for a Mac, and each of them has to change there.
#[test]
#[cfg(windows)]
fn nothing_on_windows_speaks_of_a_mac() {
    let of_mac = regex_lite::Regex::new(r"\bMacs?\b|macOS|menu bar|Finder|sudo|with your fingerprint").unwrap();
    let advanced = with_blocked("words");
    let simple = FakeDesktop::simple("words-simple", "allow * *", &DATA);
    let pages = [
        "",
        "?menu",
        "?new",
        "?off",
        "?data=session",
        "?data=today",
        "?connections",
        "?privacy",
        "?blocklists",
        "?streaming",
        "?schedule",
        "?terminal",
        "?settings",
        "?about",
        "?report",
        "?profile=Default&rules",
        "?profile=Default&limit",
        "?why&app=/Applications/Claude.app&to=s-cdn.anthropic.com",
    ];
    for (mac, page) in pages.iter().flat_map(|page| [(&advanced, page), (&simple, page)]) {
        let texts = texts(&mac.open(&format!("doorman://window/{page}")));
        assert_eq!(texts.iter().find(|text| of_mac.is_match(text)), None, "{page}");
    }
    let script = advanced.pages().open("doorman://window/pages.js").body;
    assert!(script.contains("Waiting for Windows approval…"), "{script}");
}

/// That is one of the choices, wherever there are profiles.
#[test]
fn no_profile_means_that_doorman_is_off() {
    let mac = FakeDesktop::new("off", "allow * *\n", &DATA);
    let menu = mac.click(&mac.open("doorman://window/?menu"), "Off");
    let note = "Doorman is off, so every app can connect. Choose a profile to turn it on.".to_string();
    assert!(texts(&menu).contains(&note) && !menu.contains("role=\"checkbox\""), "{menu}");
    assert!(menu.contains("aria-label=\"Profile: Off\""));
    let off = "turn itself off, so that every app can connect";
    assert_eq!(mac.questions.take(), [off], "a click in the menu needs an approval too");

    let page = mac.open("doorman://window/");
    assert!(page.contains("<h1>Off</h1>") && link(&page, "Turn Doorman off").is_none(), "{page}");
    assert!(texts(&mac.open("doorman://window/?data")).contains(&"Doorman is off, so it can’t count.".into()));
    let page = mac.click(&page, "Use Default again");
    assert!(page.contains("<h1>Default</h1>") && page.contains("In use"), "{page}");
    let page = mac.click(&page, "Off");
    let page = mac.click(&page, "Turn Doorman off");
    assert!(page.contains("<h1>Off</h1>") && link(&page, "Use Default again").is_some(), "{page}");
    assert_eq!(*mac.questions.borrow(), ["use the profile “Default”", off]);

    let page = mac.click(&page, "Default");
    assert!(texts(&page).contains(&note), "{page}");
    assert!(link(&page, "Remove this profile").is_none(), "Doorman goes back to it");
    assert!(mac.click(&page, "Use this profile").contains("In use"));
}

/// macOS asks for the password first, because nothing protects the Mac afterwards.
#[test]
fn doorman_can_quit_and_start_again() {
    let mac = FakeDesktop::new("quit", "allow * *\n", &DATA);
    let quit = "quit, so that every app can connect";
    mac.cancels.set(true);
    mac.click(&mac.open("doorman://window/?off"), "Quit Doorman…");
    assert!(!mac.has_quit.get() && mac.questions.take() == [quit], "someone has cancelled that");
    mac.cancels.set(false);
    for mode in ["advanced", "simple"] {
        mac.open(&format!("doorman://window/?mode={mode}"));
        for address in ["doorman://window/", "doorman://window/?menu"] {
            mac.click(&mac.open("doorman://window/?menu"), "Quit Doorman…");
            assert!(mac.has_quit.take(), "{mode}");
            let page = mac.open(address);
            assert!(texts(&page).contains(&"Doorman isn’t running, so every app can connect.".into()), "{page}");
            let is_simple_or_menu = mode == "simple" || address.ends_with("menu");
            assert!(
                !is_simple_or_menu || !page.contains("0 B") && !page.contains("Data limit"),
                "it can't know: {page}"
            );
            let page = mac.click(&page, "Start Doorman…");
            assert!(link(&page, "Start Doorman…").is_none() && !page.contains("role=\"alert\""), "{page}");
            assert_eq!(mac.questions.take(), [quit], "there is no firewall yet that could ask");
        }
    }
}

/// The installer of macOS can't remove anything, so Doorman does it itself.
#[test]
fn doorman_can_be_uninstalled_in_the_settings() {
    let mac = FakeDesktop::new("uninstall", "allow * *\n", &[]);
    let page = mac.click(&mac.open("doorman://window/?off"), "Settings");
    assert!(page.contains("name=\"uninstall\"") && page.contains("name=\"everything\""), "{page}");
    mac.cancels.set(true);
    mac.open("doorman://window/?settings&uninstall");
    let keep = "uninstall itself, and keep your rules for the next time";
    assert!(!mac.has_quit.get() && mac.questions.take() == [keep], "someone has cancelled that");
    mac.cancels.set(false);
    for (address, question) in
        [("", keep), ("&everything=on", "uninstall itself, with all your rules, profiles and lists")]
    {
        mac.open(&format!("doorman://window/?settings&uninstall{address}"));
        assert!(mac.has_quit.take() && mac.questions.take() == [question]);
    }
}

#[test]
fn changes_the_kind_of_a_profile() {
    let mac = FakeDesktop::new("kind", "allow * *\nblock /usr/bin/curl *\n", &[]);
    let page = mac.click(&mac.open("doorman://window/"), "Allow list");
    assert_eq!(mac.current_rules(), "block /usr/bin/curl *\nblock * *\n");
    let page = mac.click(&page, "Ask");
    assert_eq!(mac.current_rules(), "block /usr/bin/curl *\n");
    mac.click(&page, "Block list");
    assert_eq!(mac.current_rules(), "block /usr/bin/curl *\nallow * *\n");
}

/// The list holds what differs from the rest, so an app that someone picks is switched the other way.
#[test]
fn an_app_can_be_picked_before_it_connects() {
    for (kind, rules, added) in [("b", "allow * *\n", "block"), ("a", "block * *\n", "allow"), ("k", "", "allow")] {
        let mut mac = FakeDesktop::new(&format!("pick-{kind}"), rules, &[]);
        let start = mac.open("doorman://window/");
        mac.click(&start, "Add an app…");
        assert_eq!(mac.current_rules(), rules, "nothing was picked");
        mac.choice = Some("/Applications/Google Chrome.app".parse().unwrap());
        let page = mac.click(&start, "Add an app…");
        assert_eq!(state(&page, "Google Chrome"), if added == "allow" { "true" } else { "false" });
        assert_eq!(mac.current_rules(), format!("{rules}{added} /Applications/Google Chrome.app *\n"));
    }
}

const DATA: [&str; 4] = [
    "used 0 5000 5000 5000 /usr/bin/curl",
    "used 1100000 0 210300000 1254000000 /Applications/Google Chrome.app",
    "used 0 7000000 0 3000000000 /Applications/Dropbox.app",
    "session 2026-12-22 09:12:30",
];

#[test]
fn the_data_page_starts_with_the_app_that_used_the_most() {
    let mac = FakeDesktop::new("data", "allow * *\n", &DATA);
    let today = mac.click(&mac.open("doorman://window/"), "Data use");
    let chrome = "|Google Chrome|210.3 MB|8.8 Mbit/s|Others|210.3 MB|Change what Google Chrome may do|Limit its data…|";
    assert!(texts(&today).join("|").contains(&format!("{chrome}curl|5 KB|")), "{today}");
    assert!(!today.contains("Dropbox"), "it has used nothing today");
    assert!(texts(&today).contains(&"210.3 MB today, 8.8 Mbit/s now".to_string()), "{today}");
}

/// Such as from connecting a dongle until disconnecting it.
#[test]
fn the_data_page_has_the_current_session() {
    let mac = FakeDesktop::new("session", "allow * *\n", &DATA);
    let session = mac.click(&mac.open("doorman://window/?data"), "Current session");
    assert!(session.contains("<h1>Current session</h1>"), "{session}");
    assert!(texts(&session).contains(&"7.0 MB since 09:12, 8.8 Mbit/s now".to_string()), "{session}");
    let dropbox = "|Dropbox|7.0 MB|Others|7.0 MB|Change what Dropbox may do|Limit its data…|";
    assert!(texts(&session).join("|").contains(&format!("{dropbox}curl|5 KB|")), "{session}");
    assert!(!session.contains("Chrome"), "it has used nothing since: {session}");

    let page = mac.click(&session, "Reset the current session");
    assert!(mac.has_new_session.get() && page.contains("<h1>Current session</h1>"), "{page}");

    let yesterday = FakeDesktop::new("old-session", "allow * *\n", &["session 2026-12-21 23:05:00"]);
    let session = yesterday.open("doorman://window/?data=session");
    assert!(texts(&session).contains(&"0 B since yesterday 23:05, 0 Mbit/s now".to_string()), "{session}");
    let offline = FakeDesktop::new("no-session", "allow * *\n", &DATA[..3]);
    let session = offline.open("doorman://window/?data=session");
    assert!(session.contains(&*for_this_system("This Mac hasn’t been on a network yet.")), "{session}");
    assert!(link(&session, "Reset the current session").is_none(), "{session}");
}

fn with_history(name: &str) -> FakeDesktop {
    let mut mac = FakeDesktop::new(name, "allow * *\n", &DATA);
    let days = [
        "2025-12-31 7000000000 /Applications/Mail.app",
        "2026-02-28 5000000000 /Applications/Mail.app",
        "2026-11-30 3000000000 /Applications/Dropbox.app",
        "2026-12-01 40000000 /Applications/Dropbox.app",
        "2026-12-20 44000000 /Applications/Dropbox.app",
        "2026-12-20 1000000 /usr/bin/curl",
    ];
    mac.history = days.map(|line| line.parse().unwrap()).to_vec();
    mac
}

#[test]
fn a_month_has_a_column_for_each_day() {
    let mac = with_history("month");
    let month = mac.click(&mac.open("doorman://window/?data"), "This month");
    assert!(month.contains("<h1>December 2026</h1>"), "{month}");
    let chart = month.split_once("<figure").unwrap().1.split_once("</figure>").unwrap().0;
    assert_eq!(chart.matches("aria-label=\"").count(), 1 + 31, "one for the chart, and one for each day");
    let expected =
        ["85.0 MB in total", "Dropbox", "84.0 MB", "Others", "84.0 MB", "curl", "1.0 MB", "Others", "1.0 MB"];
    let words: Vec<String> = texts(&month).into_iter().filter(|text| expected.contains(&text.as_str())).collect();
    assert_eq!(words, expected);

    assert!(texts(&month).windows(2).any(|scale| scale == ["50 MB", "25 MB"]), "{month}");
    let day = mac.click(&month, "20 December: 45.0 MB");
    assert!(day.contains("<h1>20 December 2026</h1>") && texts(&day).contains(&"44.0 MB".to_string()), "{day}");
    assert!(link(&day, "1 December: 40.0 MB").is_some(), "the other days stay in reach");
    assert!(link(&day, "2 December: nothing").is_some());
}

#[test]
fn a_year_has_a_column_for_each_month() {
    let mac = with_history("year");
    let year = mac.click(&mac.open("doorman://window/?data"), "12 months");
    assert!(texts(&year).contains(&"8.09 GB in total".to_string()), "a year ago is too old: {year}");
    assert!(link(&year, "January 2026: nothing").is_some() && link(&year, "December 2025: 7.00 GB").is_none());
    let month = mac.click(&year, "February 2026: 5.00 GB");
    assert!(month.contains("<h1>February 2026</h1>") && link(&month, "28 February: 5.00 GB").is_some(), "{month}");
    assert!(link(&month, "29 February: nothing").is_none());
}

/// From the app to the site, and to the host.
#[test]
fn an_app_on_the_data_page_opens_to_show_its_sites() {
    let mut mac = FakeDesktop::new("data-sites", "allow * *\n", &BROWSER);
    let history = "2026-12-22 268400000 /Applications/Web Browser.app\n2026-12-20 5000 /usr/bin/curl";
    mac.history = history.lines().map(|line| line.parse().unwrap()).collect();
    let today = mac.open("doorman://window/?data");
    let expected = [
        "Web Browser",
        "268.4 MB",
        "8.8 Mbit/s", //
        "YouTube",
        "200.0 MB",
        "8.0 Mbit/s",
        "rr3---sn-a.googlevideo.com",
        "200.0 MB",
        "8.0 Mbit/s", //
        "Facebook",
        "68.0 MB",
        "0.80 Mbit/s",
        "www.facebook.com",
        "60.0 MB",
        "0.16 Mbit/s", //
        "static.xx.fbcdn.net",
        "8.0 MB",
        "0.64 Mbit/s",
        "203.0.113.7",
        "400 KB",
    ];
    assert!(texts(&today).windows(expected.len()).any(|part| part == expected), "{today}");
    assert!(today.contains("aria-label=\"Sites of Web Browser\"") && !today.contains("chatgpt.com"), "{today}");
    let session = texts(&mac.open("doorman://window/?data=session"));
    assert!(session.windows(3).any(|part| part == ["YouTube", "5.0 MB", "8.0 Mbit/s"]), "{session:?}");
    assert!(!session.contains(&"Facebook".into()), "only what it has used in this time: {session:?}");
    let month = texts(&mac.open("doorman://window/?data=month"));
    assert!(month.windows(2).any(|part| part == ["YouTube", "200.0 MB"]) && !month.concat().contains("bit/s"));
    assert!(!mac.open("doorman://window/?data=2026-12-20").contains("<details"), "the log has these days");
}

/// Videos have a page of their own. What else uses a lot can get a limit too.
#[test]
fn what_uses_a_lot_is_suggested_where_it_belongs() {
    let used = [
        "used 0 0 92000000 117000000 /Applications/Chat.app",
        "at media-sin6-1.cdn.whatsapp.net 0 0 60000000 60000000 /Applications/Chat.app",
        "at media-sin2-2.cdn.whatsapp.net 0 0 20000000 20000000 /Applications/Chat.app",
        "at vod7.example.net 0 0 12000000 12000000 /Applications/Chat.app",
        "at scontent.fcmb1-2.fna.fbcdn.net 0 0 0 25000000 /Applications/Chat.app",
    ];
    let mac = FakeDesktop::new("heavy", "allow * *\n", &used);
    let streaming = mac.open("doorman://window/?streaming");
    for address in ["scontent*.fbcdn.net", "vod*.example.net"] {
        assert!(link(&streaming, &format!("Add {address}")).is_some(), "{address} in {streaming}");
    }
    assert!(!streaming.contains("whatsapp"), "{streaming}");

    let page = mac.open("doorman://window/?data");
    assert!(texts(&page).windows(3).any(|part| part == ["WhatsApp", "media*.whatsapp.net", "80.0 MB"]), "{page}");
    assert!(!page.contains("vod*.example.net") && !page.contains("scontent*"), "{page}");
    let page = mac.click(&page, "Pause large downloads from media*.whatsapp.net");
    assert!(page.contains("aria-label=\"Site\" value=\"media*.whatsapp.net\""), "{page}");
    assert!(!mac.open("doorman://window/?data=year").contains("Pause large downloads"), "the log has older ones");
}

#[test]
fn the_data_page_leads_to_an_apps_switch() {
    let mac = FakeDesktop::new("data-link", "allow * *\n", &DATA);
    let page = mac.click(&mac.open("doorman://window/?data"), "Change what Google Chrome may do");
    assert!(page.contains("<h1>Default</h1>") && page.contains("210.3 MB today"), "{page}");
    assert_eq!(state(&page, "Google Chrome"), "true");
    assert_eq!(state(&page, "Dropbox"), "true", "it has no connection or rule, but it used data this month");
    assert!(mac.questions.borrow().is_empty());
}

/// With a script, a blocked upload, a browser, and one from last week.
fn with_log(name: &str) -> FakeDesktop {
    let mut mac = FakeDesktop::new(name, "allow * *\n", &[]);
    let lines = [
        (
            1,
            "2026-12-22 09:05:07|2|allow|/usr/bin/curl|/Users/me/router.sh (/bin/bash)|-|192.168.8.1:80|/api/status|90|1200",
        ),
        (1, "2026-12-22 09:06:00|0|block|/usr/bin/curl|/bin/zsh|x.ads.com|1.2.3.4:443|-|0|0|unverified (unsigned)"),
        (
            1,
            "2026-12-22 10:00:00|0+|allow|/Applications/Safari.app/Contents/MacOS/Safari|-|bank.example|1.1.1.1:443|-|5|7",
        ),
        (
            6,
            "2026-12-17 08:00:00|9|allow|/Applications/Mail.app/Contents/MacOS/Mail|-|imap.example|2.2.2.2:993|-|10|20",
        ),
    ];
    mac.log = lines.map(|(age, line)| (age, line.replace('|', "\t").parse().unwrap())).to_vec();
    mac
}

fn rows(page: &str) -> Vec<&str> {
    page.split("<tr").skip(2).map(|row| row.split_once("</tr>").unwrap().0).collect()
}

#[test]
fn the_connections_page_says_who_connects_where_and_why() {
    let mac = with_log("log");
    let page = mac.click(&mac.open("doorman://window/"), "Connections");
    let rows = rows(&page);
    assert_eq!(rows.len(), 3, "{page}");
    assert!(rows[0].contains("Safari") && rows[0].contains("bank.example"), "the latest comes first");
    assert!(rows[1].contains("x.ads.com") && rows[1].contains("Blocked"));
    assert!(rows[1].contains("No signature") && !rows[2].contains("ignature"), "{}", rows[1]);
    assert!(rows[1].contains("<small>1.2.3.4</small>") && !rows[2].contains("<small>192.168.8.1</small>"), "{page}");
    for part in ["curl", "started by router.sh", "http://192.168.8.1/api/status", ">↓ 1 KB<small>↑ 90 B</small>"] {
        assert!(rows[2].contains(part), "{part} in {}", rows[2]);
    }
}

/// A narrow window has no room for all columns. It shows the app, the place, the decision and the time, and the rest opens
/// below them, with the titles that stand above the columns otherwise.
#[test]
fn a_line_has_details_for_a_narrow_window() {
    let mac = with_log("narrow");
    let page = mac.open("doorman://window/?connections");
    let rows = rows(&page);
    for title in ["Country", "Times", "Duration", "Data", "Max speed"] {
        assert!(rows.iter().all(|row| row.contains(&format!("data-title=\"{title}\""))), "{title}: {page}");
    }
    assert!(rows[0].contains("<summary aria-label=\"Details of Safari at bank.example\">Details</summary>"), "{page}");
    let is_allowed = |row: &&str| row.contains(">Allowed<");
    assert_eq!(rows.iter().map(is_allowed).collect::<Vec<_>>(), [true, false, true], "a decision has a word: {page}");
    for (sort, chosen) in [
        ("", "Last used"),
        ("&sort=site", "Where to"),
        ("&sort=country", "Country"),
        ("&sort=-data", "Data, the other way round"),
    ] {
        let page = mac.open(&format!("doorman://window/?connections{sort}"));
        assert_eq!(choice(&page, "Sort by"), chosen, "without titles to click on");
    }
    let page = mac.open("doorman://window/?connections&regex=yes");
    assert!(page.contains("placeholder=\"Where to\""), "{page}");
    let page = mac.open("doorman://window/?connections&group=app");
    assert!(page.contains("<span class=\"number\" data-title=\"Data\">"), "a group has these too: {page}");
}

/// An app that needs its own host, a tracker, and a host of criminals.
fn with_blocked(name: &str) -> FakeDesktop {
    let mut mac = FakeDesktop::new(name, "allow * *\n", &["block /Applications/Claude.app s-cdn.anthropic.com:443"]);
    let line = |time: &str, host: &str, list: &str| {
        let app = "/Applications/Claude.app/Contents/MacOS/Claude|-";
        let signer = "Anthropic PBC (Q6L2SF6YDW)";
        let line = format!("2026-12-22 {time}|0|block|{app}|{host}|1.2.3.4:443|-|0|0|{signer}|{list}");
        (1, line.replace('|', "\t").parse().unwrap())
    };
    let [ads, scams] = [Purpose::Ads, Purpose::Scams].map(|purpose| purpose.lists()[0].address);
    mac.log = vec![
        line("09:06:00", "s-cdn.anthropic.com", ads),
        line("09:07:00", "s-cdn.anthropic.com", ads),
        line("09:08:00", "browser-intake-datadoghq.com", ads),
        line("09:09:00", "evil.example", scams),
    ];
    mac.listed = Blocklist::from("s-cdn.anthropic.com\nbrowser-intake-datadoghq.com\nevil.example\n");
    mac
}

/// macOS couldn't check the last connection, but it had an answer before.
#[test]
fn an_explanation_says_when_macos_has_confirmed_the_maker() {
    let mut mac = with_blocked("why-signature");
    let failed = mac.log[1].1.to_string().replace("Anthropic PBC (Q6L2SF6YDW)", "unverified (unavailable file -67068)");
    mac.log[1].1 = failed.parse().unwrap();
    let page = mac.open("doorman://window/?why&app=/Applications/Claude.app&to=s-cdn.anthropic.com");
    let words = texts(&page).join("|");
    for text in [
        &format!("|App by|Anthropic PBC (Q6L2SF6YDW)|{OS} confirmed that today 09:06.|"),
        &format!("|Signature not checked · {}, today 09:07.|", error_of_system(-67068)),
        "Anthropic, who made the app too",
    ] {
        assert!(words.contains(text), "{text}: {words}");
    }
    mac.click(&page, "Copy a question for an AI");
    assert!(mac.copied.borrow().contains("signed by Anthropic PBC (Q6L2SF6YDW)) from connecting"));
}

#[test]
fn a_blocked_connection_has_an_explanation() {
    let mac = with_blocked("why");
    let list = mac.open("doorman://window/?connections&days=1");
    let page = mac.click(&list, "Why was s-cdn.anthropic.com blocked for Claude?");
    let words = texts(&page).join("|");
    for text in [
        "This may be a mistake in the list.",
        "Anthropic says that its apps use this host.",
        "Anthropic PBC (Q6L2SF6YDW)",
        "Anthropic, who made the app too",
        "Files of the app, such as its pages and pictures",
        "The list Ads, trackers and malware (hBlock)",
        "Pictures or whole parts of the app can be missing.",
        "2 times",
        "in the last 30 days. Latest:",
        "09:07",
    ] {
        assert!(words.contains(text), "{text}: {words}");
    }
    let proof = link(&page, "Anthropic says so ↗").unwrap();
    assert!(proof.starts_with("web?page=https%3A%2F%2Fcode.claude.com%2F"), "{proof}");

    let allowed = mac.click(&page, "Allow for an hour…");
    let rule = "allow /Applications/Claude.app s-cdn.anthropic.com";
    assert_eq!(mac.current_rules(), format!("allow * *\n{rule} until 2026-12-22 17:00\n"));
    assert!(allowed.contains("Allowed until 17:00") && allowed.contains("Only Claude can connect there."), "{allowed}");
    let blocked = mac.click(&allowed, "Block again…");
    assert!(mac.current_rules() == "allow * *\n" && link(&blocked, "Block again…").is_none(), "{blocked}");
    let allowed = mac.click(&blocked, "Allow always…");
    assert_eq!(mac.current_rules(), format!("allow * *\n{rule}\n"));
    assert!(allowed.contains("Allowed now"), "{allowed}");
}

/// What a person can do depends on the advice. An AI can say more about each.
#[test]
fn an_explanation_never_offers_to_allow_a_host_of_criminals() {
    let mac = with_blocked("why-not");
    let list = mac.open("doorman://window/?connections&days=1");
    let fine = mac.click(&list, "Why was browser-intake-datadoghq.com blocked for Claude?");
    assert!(fine.contains("This block is fine.") && link(&fine, "Allow always…").is_some(), "{fine}");
    let left = mac.click(&fine, "Done");
    assert!(left.contains("<h1>Connections</h1>") && mac.current_rules() == "allow * *\n", "{left}");

    let page = mac.click(&list, "Why was evil.example blocked for Claude?");
    assert!(page.contains("Keep this blocked.") && link(&page, "Allow always…").is_none(), "{page}");
    assert!(link(&page, "Allow for an hour…").is_none(), "{page}");
    mac.click(&page, "Copy a question for an AI");
    let question = mac.copied.borrow().clone();
    for part in ["Claude", "Anthropic PBC", "evil.example", "Phishing and scams", "what is proven"] {
        assert!(question.contains(part), "{part}: {question}");
    }

    let gone = mac.open("doorman://window/?why&app=/usr/bin/curl&to=a.example");
    assert!(gone.contains("Doorman’s log says nothing about this in the last 30 days."), "{gone}");
}

/// Someone only wanted to know, and goes on where they were, whatever they have done on the page in between.
#[test]
fn an_explanation_leads_back_to_the_same_selection() {
    let why = "Why was s-cdn.anthropic.com blocked for Claude?";
    for (start, label) in [
        ("?connections=&days=7&search=anthropic&browsers=no&only=blocked&sort=-data&group=app", why),
        ("?connections=&from=2026-12-20&to=2026-12-22&view=columns&open=Claude%0Aclaude.ai", why),
        ("?privacy=&app=%2FApplications%2FClaude.app", "Why was s-cdn.anthropic.com blocked?"),
        ("?privacy=", why),
        ("?warning=", why),
    ] {
        let mac = with_blocked("back");
        let list = mac.open(&format!("doorman://window/{start}"));
        // In columns, a host has no such link until someone opens it.
        let first = link(&list, label)
            .unwrap_or_else(|| format!("{WHY}&back={}", start.replace('%', "%25").replace('&', "%26")));
        let page = mac.open(&format!("doorman://window/{first}"));
        let done = |page: &str| link(page, "Done").unwrap();
        let back = done(&page);
        assert_eq!(back, start);
        assert_eq!(done(&mac.click(&page, "Copy a question for an AI")), back);
        let allowed = mac.click(&page, "Allow for an hour…");
        assert_eq!((done(&allowed), done(&mac.click(&allowed, "Block again…"))), (back.clone(), back.clone()));
        assert!(mac.open("doorman://window/?privacy").contains(why), "the warning is still there");
        assert_eq!(done(&mac.click(&page, "Dismiss warning")), back);
        assert_eq!(mac.current_rules(), "allow * *\n", "that changes nothing for the app");
    }
}

const WHY: &str = "?why&app=%2FApplications%2FClaude.app&to=s-cdn.anthropic.com";

/// It only leads to pages that show something. An address that changes something, or that isn't Doorman's, has no effect.
#[test]
fn an_explanation_leads_nowhere_else() {
    let mac = with_blocked("back-only");
    for (back, expected) in [
        ("?settings%26reset=everything", "?connections=&days=30&only=blocked"),
        ("?connections%26days=7%26do=save", "?connections=&days=7"),
        ("?privacy%26block-app=*%26to=*", "?privacy="),
        ("javascript:alert(1)", "?connections=&days=30&only=blocked"),
        ("web?page=https://example.com", "?connections=&days=30&only=blocked"),
        ("", "?connections=&days=30&only=blocked"),
    ] {
        let page = mac.open(&format!("doorman://window/{WHY}&back={back}"));
        assert_eq!(link(&page, "Done").as_deref(), Some(expected), "{back}");
    }
    let page = mac.open(&format!("doorman://window/{WHY}"));
    assert_eq!(link(&page, "Done").as_deref(), Some("?connections=&days=30&only=blocked"), "from the menu");
    mac.open("doorman://window/?mode=simple");
    let page = mac.open(&format!("doorman://window/{WHY}&back=?connections%26days=7"));
    assert_eq!(link(&page, "Done").as_deref(), Some("?"), "that page is only in the advanced mode");
}

const WEATHER: &str = "/Applications/Weather.app";

/// An app that nobody has signed: it has contacted two companies that collect data, one that takes payments, and a host
/// that nobody knows.
fn with_weather(name: &str) -> FakeDesktop {
    let mut mac = FakeDesktop::new(name, "allow * *\n", &[]);
    let line = |start: &str, action: &str, host: &str, data: &str, list: &str| {
        let line = format!(
            "{start}|0|{action}|{WEATHER}/Contents/MacOS/Weather|-|{host}|1.2.3.4:443|-|{data}|unverified (unsigned)|{list}"
        );
        (30, line.replace('|', "\t").parse().unwrap())
    };
    let ads = Purpose::Ads.lists()[0].address;
    mac.log = vec![
        line("2026-12-01 08:00:00", "allow", "api.stripe.com", "1000|2000", "-"),
        line("2026-12-02 08:00:00", "allow", "app-measurement.com", "3000000|1000", "-"),
        line("2026-12-22 08:00:00", "allow", "app-measurement.com", "1000000|1000", "-"),
        line("2026-12-03 08:00:00", "block", "api.mixpanel.com", "0|0", ads),
        line("2026-12-22 09:00:00", "block", "api.mixpanel.com", "0|0", ads),
        line("2026-12-22 10:00:00", "allow", "x1.example", "10|10", "-"),
    ];
    mac.listed = Blocklist::from("api.mixpanel.com\n");
    mac
}

#[test]
fn a_report_says_whom_an_app_has_contacted() {
    let mac = with_weather("privacy");
    let apps = mac.click(&mac.open("doorman://window/?connections"), "Privacy");
    let page = mac.click(&apps, "Weather");
    let words = texts(&page).join("|");
    for text in [
        "No signature · publisher unknown",
        "4 hosts in the last 30 days",
        "Ads, statistics and reports of errors",
        "They got 4.0 MB from it.",
        "Google",
        "Mixpanel",
        "blocked 2 times",
        "Other companies",
        "Payments and subscriptions",
        "Doorman doesn’t know these",
        "x1.example",
        "new today",
    ] {
        assert!(words.contains(text), "{text}: {words}");
    }
    assert_eq!(words.matches("|new ").count(), 1, "the others have been there for longer: {words}");

    let why = mac.click(&page, "Why was api.mixpanel.com blocked?");
    assert!(why.contains("This block is fine."), "{why}");
    let blocked = mac.click(&page, "Block app-measurement.com");
    assert_eq!(mac.current_rules(), format!("allow * *\nblock {WEATHER} app-measurement.com\n"));
    assert!(blocked.contains("<h1>Weather</h1>") && link(&blocked, "Block app-measurement.com").is_none(), "{blocked}");
    let allowed = mac.click(&blocked, "Allow app-measurement.com");
    assert!(mac.current_rules() == "allow * *\n", "{allowed}");
}

/// The log of a month can be large.
#[test]
fn reports_go_through_finished_days_once() {
    let mac = with_weather("privacy-days");
    let pages = mac.pages();
    for reads in [&["2026-12-01 to 2026-12-03", "1"][..], &["1"]] {
        let page = pages.open("doorman://window/?privacy&app=/Applications/Weather.app").body;
        assert!(page.contains("They got 4.0 MB from it.") && page.contains("blocked 2 times"), "{page}");
        assert_eq!(mac.reads.take(), reads);
    }
    let why = pages.open("doorman://window/?why&app=/Applications/Weather.app&to=api.mixpanel.com").body;
    assert!(why.contains("This block is fine."), "{why}");
    assert_eq!(mac.reads.take(), ["1"], "it needs the same days");
}

/// The rest is there too, but nobody has to read it.
#[test]
fn what_is_worth_a_look_comes_first() {
    let mut mac = with_blocked("look");
    mac.log.extend(with_weather("look-2").log.clone());
    let cloudd = "2026-12-22 08:00:00|0|allow|/usr/libexec/cloudd|-|gateway.icloud.com|1.2.3.4:443|-|1|1|Apple|-";
    mac.log.push((1, cloudd.replace('|', "\t").parse().unwrap()));
    let page = mac.open("doorman://window/?privacy");
    let (first, apps) = page.split_once("<h2 class=\"section\">Apps</h2>").unwrap();
    let (apps, macos) = apps.split_once(&format!("<h2 class=\"section\">Parts of {OS}</h2>")).unwrap();
    assert!(first.contains("Worth a look") && first.contains("s-cdn.anthropic.com") && first.contains("evil.example"));
    assert!(!first.contains("browser-intake-datadoghq.com") && !first.contains("api.mixpanel.com"), "{first}");
    assert!(apps.find("Weather").unwrap() < apps.find("Claude").unwrap(), "it has contacted more of those: {apps}");
    assert!(
        apps.contains("2 companies for ads, statistics or errors") && apps.contains("3 hosts, 3 blocked"),
        "{apps}"
    );
    assert!(macos.contains("cloudd") && !apps.contains("cloudd"), "{macos}");
    let why = mac.click(&page, "Why was s-cdn.anthropic.com blocked for Claude?");
    mac.click(&why, "Allow always…");
    assert!(!mac.open("doorman://window/?privacy").contains("Why was s-cdn.anthropic.com blocked"), "that is settled");
}

#[test]
fn a_warning_goes_away_once_someone_has_dealt_with_it() {
    let mac = with_blocked("dealt");
    let page = mac.open("doorman://window/?privacy");
    let why = mac.click(&page, "Why was evil.example blocked for Claude?");
    let back = mac.click(&why, "Done");
    assert!(back.contains("<h1>Privacy</h1>") && link(&back, "Why was evil.example blocked for Claude?").is_some());
    let why = mac.click(&mac.click(&back, "Why was evil.example blocked for Claude?"), "Dismiss warning");
    let back = mac.click(&why, "Done");
    assert!(link(&back, "Why was evil.example blocked for Claude?").is_none(), "only now: {back}");
    assert!(link(&back, "Why was s-cdn.anthropic.com blocked for Claude?").is_some(), "the other one is still there");
    let page = mac.click(&back, "Dismiss: Claude → s-cdn.anthropic.com");
    assert!(!page.contains("Worth a look") && mac.current_rules() == "allow * *\n", "{page}");
    let list = mac.open("doorman://window/?connections&days=30&only=blocked");
    assert!(link(&list, "Why was evil.example blocked for Claude?").is_some(), "it is still blocked, and in the list");
}

/// The reports are still there.
#[test]
fn someone_can_switch_the_warnings_off() {
    let mac = with_blocked("quiet");
    let settings = mac.open("doorman://window/?settings");
    assert_eq!(state(&settings, "In the window"), "true");
    let settings = mac.click(&settings, "No warnings");
    assert_eq!(state(&settings, "No warnings"), "true");
    let page = mac.open("doorman://window/?privacy");
    assert!(!page.contains("Worth a look") && page.contains("Claude"), "{page}");
}

#[test]
fn someone_can_block_a_site_that_imitates_another_one_for_every_app() {
    let mut mac = with_weather("imitation");
    let line = "2026-12-22 08:00:00|0|allow|/Applications/Firefox.app/Contents/MacOS/firefox|-|www.paypa1.com|1.2.3.4:443|-|1|1|-|-";
    mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    let page = mac.open("doorman://window/?privacy");
    let (imitation, unsigned) =
        (page.find("This looks like paypal.com").unwrap(), page.find("This app has no signature").unwrap());
    assert!(imitation < unsigned, "{page}");
    let page = mac.click(&page, "Block Firefox → www.paypa1.com");
    assert_eq!(mac.current_rules(), "allow * *\nblock * *.paypa1.com\n");
    assert!(!page.contains("This looks like paypal.com"), "{page}");
    let page = mac.click(&page, "Block Weather");
    assert!(
        mac.current_rules().ends_with("block /Applications/Weather.app *\n") && !page.contains("Worth a look"),
        "{page}"
    );
}

/// A look-alike that Firefox has reached, and a host of criminals that Claude has tried to reach.
fn with_warnings(name: &str) -> FakeDesktop {
    let mut mac = with_blocked(name);
    let line = "2026-12-22 08:00:00|0|allow|/Applications/Firefox.app/Contents/MacOS/firefox|-|www.paypa1.com|1.2.3.4:443|-|1|1|-|-";
    mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    mac
}

/// As the notification has it.
fn warning(kind: WarningKind, app: &str, to: &str) -> String {
    let (app, to, text) = (app.parse().unwrap(), Some(to.parse().unwrap()), String::new());
    Warning { kind, app, to, text }.address()
}

/// In both modes, and nobody ends up in the other one.
#[test]
fn a_notification_leads_to_its_own_warning() {
    let imitation = warning(WarningKind::Imitation, "/Applications/Firefox.app", "www.paypa1.com");
    let scam = warning(WarningKind::Scam, "/Applications/Claude.app", "evil.example");
    assert_ne!(imitation, scam, "otherwise macOS would show only the latest");
    for (mode, back) in [("simple", "?"), ("advanced", "?privacy")] {
        let mac = with_warnings(&format!("own-{mode}"));
        mac.open(&format!("doorman://window/?mode={mode}"));
        let page = mac.open(&format!("doorman://window/{scam}"));
        let words = texts(&page).join("|");
        for text in ["|evil.example|Claude · Default profile|", "Keep this blocked.", "Phishing and scams", "09:09"] {
            assert!(words.contains(text), "{mode}, {text}: {words}");
        }
        assert!(!words.contains("paypa1") && link(&page, "Allow for an hour…").is_none(), "{words}");
        assert_eq!(link(&page, "Done").as_deref(), Some(back));
        assert_eq!(link(&page, "Review 2 other warnings").as_deref(), Some("?warning"));

        let page = mac.open(&format!("doorman://window/{imitation}"));
        let words = texts(&page).join("|");
        assert!(words.contains("|www.paypa1.com|Firefox · Default profile|"), "{words}");
        assert!(words.contains("This looks like paypal.com, but it is another address."), "{words}");
        assert!(!words.contains("evil.example"), "{words}");
        let page = mac.click(&page, "Block in every app…");
        assert_eq!(mac.current_rules(), "allow * *\nblock * *.paypa1.com\n");
        assert!(page.contains("Doorman blocks www.paypa1.com for Firefox now."), "it says what became of it: {page}");
        let settings = fs::read_to_string(mac.folder.join("settings")).unwrap();
        assert!(settings.contains(&format!("mode {mode}\n")), "{settings}");
    }
}

/// Such as when someone comes back to an old notification.
#[test]
fn a_resolved_warning_says_what_became_of_it() {
    let mac = with_warnings("resolved");
    let scam = warning(WarningKind::Scam, "/Applications/Claude.app", "evil.example");
    let page = mac.click(&mac.open(&format!("doorman://window/{scam}")), "Dismiss warning");
    assert!(page.contains("You have dismissed this warning.") && mac.current_rules() == "allow * *\n", "{page}");
    assert!(link(&page, "Dismiss warning").is_none() && page.contains("Keep this blocked."), "{page}");
    assert!(!mac.open("doorman://window/?privacy").contains("evil.example"));
    let page = mac.click(&page, "Restore warning");
    assert!(link(&page, "Dismiss warning").is_some(), "{page}");
    assert!(mac.open("doorman://window/?privacy").contains("evil.example"));

    let mistake = warning(WarningKind::Mistake, "/Applications/Claude.app", "s-cdn.anthropic.com");
    let page = mac.click(&mac.open(&format!("doorman://window/{mistake}")), "Allow for an hour…");
    assert!(page.contains("Allowed until 17:00") && link(&page, "Block again…").is_some(), "{page}");
    let page = mac.click(&page, "Block again…");
    assert!(page.contains("This may be a mistake in the list.") && mac.current_rules() == "allow * *\n", "{page}");

    let old = warning(WarningKind::Imitation, "/Applications/Old App.app", "www.paypa1.com");
    let page = mac.open(&format!("doorman://window/{old}"));
    assert!(page.contains("This warning is no longer open."), "{page}");
    assert!(page.contains("www.paypa1.com") && page.contains("Old App"), "it still says what it was: {page}");
}

/// The first page is there at once, and a long log is only read now and then.
#[test]
fn the_simple_window_counts_the_open_warnings() {
    let mac = with_warnings("count");
    let pages = mac.pages();
    let window = || open(&pages, "doorman://window/?");
    let first = open(&pages, "doorman://window/?mode=simple");
    assert!(!first.contains("Review") && mac.reads.take().is_empty(), "nobody waits for the window: {first}");
    let page = window();
    assert_eq!(link(&page, "Review 3 warnings").as_deref(), Some("?warning"), "{page}");
    mac.reads.take();
    assert!(
        link(&window(), "Review 3 warnings").is_some() && mac.reads.take().is_empty(),
        "nobody reads the log again"
    );
    let list = open(&pages, "doorman://window/?warning");
    assert!(!list.contains("<nav") && link(&list, "Done").as_deref() == Some("?"), "{list}");
    for title in ["Firefox → www.paypa1.com", "Claude → evil.example"] {
        open(&pages, &link(&list, &format!("Dismiss: {title}")).unwrap());
    }
    let page = window();
    let address = link(&page, "Review 1 warning").unwrap();
    assert!(open(&pages, &address).contains("s-cdn.anthropic.com"), "it leads to that one: {address}");
    // Doorman allows it now, so there is nothing to look at any more.
    open(&pages, "doorman://window/?why&app=%2FApplications%2FClaude.app&to=s-cdn.anthropic.com&allow=always");
    assert!(!window().contains("Review 1 warning"));
    fs::write(mac.folder.join("dismissed"), "").unwrap();
    assert!(window().contains("Review 2 warnings"));
    open(&pages, "doorman://window/?settings&warnings=off");
    assert!(!window().contains("Review 2 warnings"));
}

/// Most people use that mode. The menu opens the window for it.
#[test]
fn the_simple_mode_explains_a_block_too() {
    let mac = with_blocked("why-simple");
    mac.open("doorman://window/?mode=simple");
    let menu = mac.open("doorman://window/?menu");
    let address = link(&menu, "Why is Claude blocked?").unwrap();
    assert!(address.starts_with("open?why&app="), "{address}");
    let window = mac.open("doorman://window/?");
    let page = mac.click(&window, "Why is Claude blocked?");
    assert!(page.contains("This may be a mistake in the list.") && !page.contains("<nav"), "{page}");
    let allowed = mac.click(&page, "Allow always…");
    assert!(mac.current_rules().contains("allow /Applications/Claude.app s-cdn.anthropic.com"), "{allowed}");
    assert_eq!(link(&allowed, "Done").as_deref(), Some("?"));
}

#[test]
fn the_menu_leads_to_the_explanation_of_a_block() {
    let mac = with_blocked("why-menu");
    let menu = mac.open("doorman://window/?menu");
    let address = link(&menu, "Why is it blocked?").unwrap();
    let page = mac.open(&format!("doorman://window/{}", address.strip_prefix("open").unwrap()));
    assert!(page.contains("This may be a mistake in the list."), "{page}");
    mac.click(&page, "Allow always…");
    assert!(link(&mac.open("doorman://window/?menu"), "Why is it blocked?").is_none(), "it isn't any more");
}

/// The servers of a call have no names. So it is about all calls of the app, and so is what someone can do about it.
#[test]
fn the_menu_explains_a_blocked_call() {
    let app = "/Applications/WhatsApp.app";
    let line =
        format!("2026-12-22 09:06:00|0|block|{app}/Contents/MacOS/WhatsApp|-|-|203.0.113.7:3478|-|0|0|-|-|call|-|0");
    let rules = format!("allow * *\nblock {app} calls\n");
    let mut mac = FakeDesktop::new("why-calls", &rules, &[&format!("new block {app} calls")]);
    mac.log = vec![(1, line.replace('|', "\t").parse().unwrap())];
    let address = link(&mac.open("doorman://window/?menu"), "Why is it blocked?").unwrap();
    let page = mac.open(&format!("doorman://window/{}", address.strip_prefix("open").unwrap()));
    let words = texts(&page).join("|");
    assert!(words.contains("|Calls, games etc.|WhatsApp · Default profile|"), "{words}");
    assert!(!words.contains("203.0.113.7"), "{words}");
    assert!(words.contains(&format!("Your rule is: block {app} calls")), "{words}");
    mac.click(&page, "Allow always…");
    assert_eq!(mac.current_rules(), format!("allow * *\nallow {app} calls\n"));
}

/// A check that macOS couldn't finish is no reason to doubt a program, so only the details have it.
#[test]
fn the_details_say_what_macos_has_found_out_about_a_signature() {
    let mut mac = FakeDesktop::new("signatures", "allow * *\n", &[]);
    let details = |mac: &FakeDesktop, app: &str| {
        let page =
            mac.open(&format!("doorman://window/?connections&days=1&view=columns&open={app}%0Aa.example%0Aa.example"));
        let texts = texts(&page);
        let start = texts.iter().position(|text| text == "Signed by").unwrap_or_else(|| panic!("{texts:?}"));
        texts[start + 1..].iter().take_while(|text| !text.contains(" lines, ")).cloned().collect::<Vec<_>>()
    };
    let line = |time: &str, app: &str, signer: &str| {
        let line = format!("2026-12-22 {time}|0|allow|{app}|-|a.example|1.2.3.4:443|-|0|0|{signer}");
        (1, line.replace('|', "\t").parse().unwrap())
    };
    mac.log = vec![
        line("09:00:00", "/usr/bin/nc", "Apple"),
        line("09:10:00", "/usr/bin/nc", "unverified (quit)"),
        line("09:00:00", "/usr/bin/tool", "unverified (ad hoc)"),
        line("09:00:00", "/usr/bin/old", "nobody"),
    ];
    let nc = ["Apple", "Checked 09:00", "Signature not checked · the program had quit, 09:10"];
    assert_eq!(details(&mac, "nc"), nc);
    assert_eq!(details(&mac, "tool"), ["Ad hoc signature · publisher unverified", "Checked 09:00"]);
    assert_eq!(details(&mac, "old"), ["Legacy result · reason unavailable"]);
    let list = mac.open("doorman://window/?connections&days=1");
    assert_eq!(list.matches("ignature").count(), 1, "only the one that is confirmed: {list}");
}

/// Only these are loaded. The days before today don't change, so a page that looks again asks only for today's connections.
#[test]
fn the_connections_page_shows_any_days_that_are_kept() {
    let mut mac = FakeDesktop::new("days", "allow * *\n", &[]);
    let line = |day: &str, host: &str| {
        let line = format!("{day} 09:00:00|0|allow|/usr/bin/curl|-|{host}|1.2.3.4:443|-|5|1000|Apple");
        (0, line.replace('|', "\t").parse().unwrap())
    };
    mac.log = vec![
        line("2025-07-20", "old.example"),
        line("2026-12-20", "a.example"),
        line("2026-12-21", "a.example"),
        line("2026-12-22", "a.example"),
    ];
    let open = |address: &str| mac.open(&format!("doorman://window/?connections{address}"));
    let page = open("&days=1");
    assert_eq!((state(&page, "Today"), state(&page, "Other days…")), ("true", "false"));
    assert_eq!(link(&page, "Other days…").as_deref(), Some("?connections=&from=2026-12-21&to=2026-12-21"));
    mac.reads.take();

    let page = mac.click(&page, "Other days…");
    assert_eq!((state(&page, "Today"), state(&page, "Other days…"), rows(&page).len()), ("false", "true", 1));
    assert!(
        page.contains("name=\"from\" required min=\"2025-07-20\" max=\"2026-12-22\" value=\"2026-12-21\""),
        "{page}"
    );
    assert!(page.contains("The log begins on 20 July 2025.") && !page.contains("data-live"), "nothing changes: {page}");
    assert!(open("&from=2026-01-01&to=2026-01-31").contains("There are no connections to show."));
    let page = open("&from=2025-07-01&to=2025-07-31&search=old");
    assert!(rows(&page)[0].contains("old.example") && rows(&page)[0].contains("20 Jul 2025"), "{page}");
    assert_eq!(
        open("&from=2025-07-20").matches("old.example").count(),
        page.matches("old.example").count(),
        "a single day"
    );
    assert_eq!(mac.reads.take(), ["2026-12-21", "2025-07-20", "2025-07-20"], "nothing else");

    let mut new = FakeDesktop::new("first-day", "allow * *\n", &[]);
    new.log = vec![line("2026-12-22", "a.example")];
    let page = new.click(&new.open("doorman://window/?connections"), "Other days…");
    assert!(page.contains("The log begins today.") && page.contains("value=\"2026-12-22\""), "{page}");
    assert!(!page.contains("value=\"2026-12-21\"") && rows(&page).len() == 1, "there is nothing before: {page}");

    let (pages, lines) = (mac.pages(), |body: &str| body.matches("data-title=\"Times\">3</td>").count());
    let week = || pages.open("doorman://window/?connections&days=7").body;
    assert!(rows(&week())[0].contains("22 Dec<") && mac.reads.take().len() == 2, "this year goes without saying");
    let pages = mac.pages();
    let week = || pages.open("doorman://window/?connections&days=7").body;
    assert_eq!((lines(&week()), mac.reads.take()), (1, vec!["2026-12-20 to 2026-12-21".to_string(), "1".to_string()]));
    assert_eq!((lines(&week()), mac.reads.take()), (1, vec!["1".to_string()]), "it knows the others");
    pages.open("doorman://window/?connections&days=7&group=date");
    assert_eq!(mac.reads.take(), ["2026-12-20 to 2026-12-21", "1"], "lines for each day are others");
}

/// The rules page looks at 30 days each second.
#[test]
fn the_rules_page_counts_finished_days_once() {
    let mut mac = FakeDesktop::new("rule-uses", "block * *.a.com\n", &[]);
    let line = |time: &str| {
        let line = format!("2026-12-{time}|0|block|/usr/bin/curl|-|x.a.com|1.2.3.4:443|-|0|0|Apple");
        (0, line.replace('|', "\t").parse().unwrap())
    };
    mac.log = vec![line("20 09:00:00"), line("21 09:00:00"), line("22 10:00:00")];
    let pages = mac.pages();
    for reads in [&["2026-12-20 to 2026-12-21", "1"][..], &["1"]] {
        let page = pages.open("doorman://window/?profile=Default&rules").body;
        assert!(page.contains("<td class=\"number\">3</td><td class=\"number\">22 Dec</td>"), "{page}");
        assert_eq!(mac.reads.take(), reads);
    }
    let rule = "block * *.a.com";
    pages.open(&format!("doorman://window/?profile=Default&rules&unrule={rule}"));
    assert_eq!(mac.reads.take(), ["2026-12-20 to 2026-12-21", "1"], "other rules have other uses");
}

/// From an app to its sites and their hosts, as from one folder to the next.
#[test]
fn the_connections_can_be_browsed_as_in_finder() {
    let mut mac = FakeDesktop::new("finder", "allow * *\n", &[]);
    let web = "/Applications/Web.app/Contents/MacOS/Web|-";
    let lines = [
        "09:06:00|75|allow|/usr/bin/curl|/bin/zsh|a.example|1.2.3.4:443|-|5|9000|Apple".to_string(),
        format!("09:07:00|7500+|allow|{web}|www.facebook.com|1.2.3.5:443|-|400|7000000|Apple|-|-|-|7"),
        format!("09:08:00|0|allow|{web}|static.xx.fbcdn.net|1.2.3.6:443|-|5|1000|Apple"),
        format!("09:09:00|0|block|{web}|ads.example.net|1.2.3.6:443|-|0|0|Apple|My ads"),
    ];
    mac.log = lines.map(|line| (1, format!("2026-12-22 {line}").replace('|', "\t").parse().unwrap())).to_vec();
    mac.countries = Countries::from(&b"\0\0\0\x03\x01\x02\x03\0US\x01\x02\x03\x06LK\x01\x02\x04\0\0\0"[..]);
    let columns = |page: &str| -> Vec<Vec<String>> {
        let entries = |column: &str| texts(&format!("<main{}", column.split_once("</ul>").unwrap().0));
        page.split("<ul class=\"column\"").skip(1).map(entries).collect()
    };

    let page = mac.click(&mac.open("doorman://window/?connections"), "Columns");
    assert_eq!(columns(&page), [["Web", "7.0 MB", "curl", "9 KB"]], "{page}");
    let page = mac.click(&page, "Web");
    assert_eq!(columns(&page)[1], ["example.net", "blocked", "Facebook", "7.0 MB"], "{page}");
    let page = mac.click(&page, "Facebook");
    assert_eq!(columns(&page)[2], ["static.xx.fbcdn.net", "1 KB", "www.facebook.com", "7.0 MB"], "{page}");
    assert!(tag(&page, "Facebook").unwrap().contains("aria-current") && !page.contains("<dl>"), "{page}");
    let page = mac.click(&page, "www.facebook.com");
    let details = texts(&format!("<main{}", page.split_once("<dl>").unwrap().1)).join(" ");
    for part in [
        "Country United States",
        "Duration 2 h 5 min still open",
        "Download 7.0 MB Upload 400 B",
        "Max speed 8.0 Mbit/s",
    ] {
        assert!(details.contains(part), "{part} in {details}");
    }
    let blocked = mac.click(&mac.click(&page, "example.net"), "ads.example.net");
    assert!(blocked.contains("blocked it, because of the list My ads"), "{blocked}");

    let page = mac.click(&page, "Icons");
    assert!(page.contains("<dl>") && link(&page, "Web").is_some(), "the path leads back: {page}");
    let page = mac.click(&page, "All");
    assert!(link(&page, "Web").is_some() && link(&page, "curl").is_some() && !page.contains("<dl>"), "{page}");
    let page = mac.click(&page, "Web");
    assert!(link(&page, "Facebook").is_some() && link(&page, "curl").is_none(), "{page}");

    let by_country = |view: &str| mac.open(&format!("doorman://window/?connections&days=1&view={view}&group=country"));
    assert_eq!(columns(&by_country("columns")), [["Sri Lanka", "1 KB", "United States", "7.0 MB"]]);
    let icons = by_country("icons");
    assert!(texts(&icons).windows(2).any(|part| part == ["United States", "Web"]), "a heading: {icons}");
    let sorted = mac.open("doorman://window/?connections&days=1&view=columns&sort=-data");
    assert_eq!((columns(&sorted)[0][0].as_str(), choice(&sorted, "View as")), ("curl", "Columns"));
    let list = mac.click(&page, "List");
    assert!(list.contains("<table") && list.contains("icon?app=") && !list.contains("open="), "{list}");
}

/// A host can have many of them.
#[test]
fn the_connections_page_has_the_addresses_of_a_host() {
    let mut mac = FakeDesktop::new("addresses", "allow * *\n", &[]);
    let line = |minute: u8, host: &str, address: &str| {
        let line = format!("2026-12-22 09:{minute:02}:00|1|allow|/usr/bin/curl|-|{host}|{address}|-|5|7");
        (1, line.replace('|', "\t").parse().unwrap())
    };
    mac.log = vec![
        line(1, "www.a.example", "1.2.3.4:443"),
        line(2, "www.a.example", "1.2.3.5:443"),
        line(3, "www.a.example", "[2001:db8::7]:443"),
        line(3, "www.a.example", "1.2.3.5:443"),
        line(4, "cdn.a.example", "1.2.3.9:443"),
    ];
    let page = mac.open("doorman://window/?connections&days=1");
    let one = "<small title=\"1.2.3.4, 1.2.3.5, 2001:db8::7\">1.2.3.5 and 2 more</small>";
    let words = texts(&page).join("|");
    assert!(page.contains(one) && words.contains("|www.a.example|Allowed|1.2.3.5 and 2 more|"), "{page}");
    assert!(words.contains("|cdn.a.example|Allowed|1.2.3.9|"), "{words}");
    let page = mac.open("doorman://window/?connections&days=1&by=domain");
    assert!(texts(&page).contains(&"such as cdn.a.example, 1.2.3.9 and 3 more".into()), "{page}");
    let page = mac.open("doorman://window/?connections&days=1&view=columns&open=curl%0Aa.example%0Awww.a.example");
    assert!(
        texts(&page).windows(3).any(|part| part == ["Address", "1.2.3.5:443", "also 1.2.3.4, 2001:db8::7"]),
        "{page}"
    );
}

/// The highest one, and the one right now. Older versions have only recorded the average.
#[test]
fn the_connections_page_has_the_speed_of_downloads() {
    let mut mac = FakeDesktop::new("speed-log", "allow * *\n", &[]);
    let downloads = [
        ("a.example", 6_000_000, 10, "75000", "2000000"), // 4.8 Mbit/s on average
        ("b.example", 15_000_000, 1, "-", "-"),
        ("c.example", 90, 0, "-", "-"),
    ];
    for (host, bytes, seconds, now, most) in downloads {
        let line = format!(
            "2026-12-22 09:06:00|60|allow|/usr/bin/curl|-|{host}|1.2.3.4:443|-|5|{bytes}|-|-|-|{now}|{seconds}|-|{most}"
        );
        mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    }
    let page = mac.open("doorman://window/?connections");
    let speeds_of = |page: &str| -> Vec<Vec<String>> {
        let speeds = |row: &&str| texts(&format!("<main{row}")).into_iter().filter(|text| text.contains("Mbit/s"));
        rows(page).iter().map(|row| speeds(row).collect()).collect()
    };
    assert_eq!(speeds_of(&page), [vec!["16.0 Mbit/s", "0.60 Mbit/s now"], vec!["120 Mbit/s"], vec![]], "{page}");
    assert!(texts(&page).contains(&"Max speed".into()), "{page}");
    let on_average: Vec<bool> = rows(&page).iter().map(|row| row.contains("on average")).collect();
    assert_eq!(on_average, [false, true, false]);
    let fast = mac.open("doorman://window/?connections&days=1&faster=16");
    assert_eq!(speeds_of(&fast), [["120 Mbit/s"]], "16 isn't more than 16: {fast}");
    assert!(fast.contains("value=\"16\""), "{fast}");
    copy_for_ai(&mac, &fast);
    assert!(mac.copied.borrow().contains("b.example") && !mac.copied.borrow().contains("a.example"));
    assert_eq!(speeds_of(&mac.open("doorman://window/?connections&days=1&faster=")).len(), 3);

    let page = mac.click(&page, "7 days");
    assert!(page.contains("16.0 Mbit/s"), "{page}");
    copy_for_ai(&mac, &page);
    let table = mac.copied.borrow();
    assert!(table.contains("Mbit/s while downloading,max Mbit/s") && table.contains(",4.80,16.00,"), "{table}");
}

#[test]
fn the_connections_can_be_sorted_and_grouped() {
    let mut mac = FakeDesktop::new("arrange", "allow * *\n", &[]);
    let lines = [
        "2026-12-22 09:06:00|75|allow|/usr/bin/curl|-|a.example|1.2.3.4:443|-|5|9000|-",
        "2026-12-22 09:07:00|7500+|allow|/Applications/Web.app/Contents/MacOS/Web|-|www.facebook.com|1.2.3.5:443|-|5|7000|-",
        "2026-12-22 09:08:00|0|allow|/Applications/Web.app/Contents/MacOS/Web|-|static.xx.fbcdn.net|1.2.3.6:443|-|5|1000|-",
    ];
    mac.log = lines.map(|line| (1, line.replace('|', "\t").parse().unwrap())).to_vec();
    mac.countries = Countries::from(&b"\0\0\0\x03\x01\x02\x03\0US\x01\x02\x03\x06LK\x01\x02\x04\0\0\0"[..]);
    let order = |page: &str| {
        let hosts = ["a.example", "www.facebook.com", "static.xx.fbcdn.net"];
        let mut found: Vec<(usize, &str)> =
            hosts.iter().filter_map(|host| Some((page.split_once("<table")?.1.find(host)?, *host))).collect();
        found.sort();
        found.into_iter().map(|(_, host)| host).collect::<Vec<_>>()
    };
    let page = mac.open("doorman://window/?connections");
    assert_eq!(order(&page), ["static.xx.fbcdn.net", "www.facebook.com", "a.example"]);
    let page = mac.click(&page, "Sort by data");
    assert_eq!(order(&page), ["a.example", "www.facebook.com", "static.xx.fbcdn.net"]);
    let page = mac.click(&page, "Sort by data");
    assert_eq!(order(&page), ["static.xx.fbcdn.net", "www.facebook.com", "a.example"], "the other way round");
    let page = mac.click(&page, "Sort by duration");
    assert_eq!(order(&page), ["www.facebook.com", "a.example", "static.xx.fbcdn.net"]);
    let words = texts(&page);
    assert!(words.windows(3).any(|part| part == ["United States", "1", "1 min"]), "{words:?}");
    assert!(words.windows(4).any(|part| part == ["United States", "1", "2 h 5 min", "still open"]), "{words:?}");
    assert!(words.windows(3).any(|part| part == ["Sri Lanka", "1", "under 1 s"]), "{words:?}");
    let page = mac.click(&page, "Sort by country");
    assert_eq!(order(&page)[0], "static.xx.fbcdn.net", "from A to Z: {page}");

    assert_eq!(choice(&page, "Group by"), "None");
    let grouped = |by: &str| mac.open(&format!("doorman://window/?connections&days=1&group={by}"));
    let page = grouped("site");
    assert_eq!(choice(&page, "Group by"), "Site");
    let groups: Vec<&str> = page.split("<details class=\"group\"").skip(1).collect();
    assert_eq!(groups.len(), 2, "{page}");
    assert!(
        !groups.iter().any(|group| group.split_once('>').unwrap().0.contains(" open")),
        "a click opens one: {page}"
    );
    let facebook = groups.iter().find(|group| group.contains("Facebook")).unwrap();
    assert!(
        facebook.contains("www.facebook.com")
            && facebook.contains("static.xx.fbcdn.net")
            && facebook.contains("icon?site=")
    );
    let page = grouped("app");
    let web = page.split("<details class=\"group\"").find(|group| group.contains("<strong>Web</strong>")).unwrap();
    assert!(web.contains("icon?app=") && web.contains("8 KB") && web.contains("2 countries"), "{page}");
    assert!(texts(&grouped("date")).contains(&"22 December 2026".into()));
    assert!(texts(&grouped("decision")).contains(&"Allowed".into()));
    assert!(!grouped("").contains("class=\"group\""));

    let page = mac.click(
        &mac.open("doorman://window/?connections&days=1&search=^static"),
        "Search with patterns (regular expressions)",
    );
    assert_eq!(order(&page), ["static.xx.fbcdn.net"]);
    assert!(page.contains("placeholder=\"Pattern, such as ^(ads|track)\""), "{page}");
    assert!(
        page.contains("name=\"in-program\"") && page.contains("name=\"in-last\""),
        "each column has a field: {page}"
    );
    let page = mac.open("doorman://window/?connections&days=1&regex=yes&in-program=Web&in-site=!facebook");
    assert_eq!(order(&page), ["static.xx.fbcdn.net"]);
    assert!(page.contains("name=\"in-site\" value=\"!facebook\""), "{page}");
    assert_eq!(order(&mac.click(&page, "Sort by data")), ["static.xx.fbcdn.net"], "a click elsewhere keeps them");
    let page = mac.click(&page, "Search with patterns (regular expressions)");
    assert!(order(&page).len() == 3 && !page.contains("in-site"), "the switch turns them off: {page}");
    let page = mac.open("doorman://window/?connections&days=1&regex=yes&search=ads(");
    assert!(page.contains("“ads(” isn’t a regular expression") && order(&page).is_empty(), "{page}");
}

/// The time and the view stay, because they say what someone looks at.
#[test]
fn the_connections_can_be_reset() {
    let mac = with_log("reset");
    let usual = "?connections=&days=7&view=columns";
    let reset = |change: &str| link(&mac.open(&format!("doorman://window/{usual}&{change}")), "Reset");
    for change in [
        "search=curl",
        "only=blocked",
        "country=LK",
        "browsers=no",
        "exported=no",
        "by=domain",
        "regex=yes",
        "faster=1",
        "group=app",
        "sort=data",
        "open=curl&group=app",
    ] {
        assert_eq!(reset(change).as_deref(), Some(usual), "{change}");
    }
    assert_eq!((reset(""), reset("open=curl")), (None, None), "there is nothing to reset");
}

/// The full paths are in the export.
#[test]
fn what_started_a_program_is_short_on_the_page() {
    let mut mac = FakeDesktop::new("short", "allow * *\n", &[]);
    let terminal = "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";
    let line = format!(
        "2026-12-22 09:06:00|0|allow|/usr/bin/curl|/Users/me/My Scripts/run it.sh (/bin/bash) < /bin/zsh < {terminal}|-|1.2.3.4:443|-|0|0"
    );
    mac.log = vec![(1, line.replace('|', "\t").parse().unwrap())];
    let page = mac.open("doorman://window/?connections");
    assert!(page.contains(">started by run it.sh, zsh, Terminal<"), "{page}");
}

#[test]
fn the_connections_can_be_narrowed_down() {
    let mac = with_log("search");
    let count = |page: &str| rows(page).len();
    let page = mac.click(&mac.open("doorman://window/?connections"), "7 days");
    assert_eq!(count(&page), 4);
    let without = mac.click(&page, "Hide web browsers");
    assert!(count(&without) == 3 && !without.contains("bank.example"), "{without}");
    assert_eq!(count(&mac.click(&without, "Hide web browsers")), 4);
    for (search, expected) in [("CURL", 2), ("router.sh", 1), ("ads.com", 1), ("192.168", 1), ("nothing", 0)] {
        assert_eq!(
            count(&mac.open(&format!("doorman://window/?connections&days=7&search={search}"))),
            expected,
            "{search}"
        );
    }
}

#[test]
fn exports_exactly_the_connections_on_the_page() {
    let mac = with_log("export");
    let pages = mac.pages();
    let page = open(&pages, "doorman://window/?connections&days=7&browsers=no&search=curl");
    let curl: Vec<LoggedConnection> = mac.log[..2].iter().map(|(_, line)| line.clone()).collect();
    let summaries = summarize(curl);
    let preview = open(&pages, &link(&page, "Copy for an AI…").unwrap());
    let copied = open(&pages, &link(&preview, "Copy 2 rows").unwrap());
    let table = csv(&Filter::default(), &summaries, &mac.countries);
    assert_eq!(*mac.copied.borrow(), question_for_ai(&Filter::default()) + &table);
    assert!(copied.contains("Copied 2 rows. Paste them into a chat with an AI."), "{copied}");
    mac.click(&page, "Save as a file…");
    assert_eq!(*mac.saved.borrow(), [("Doorman connections.csv".to_string(), table)]);
}

/// 787 of them, 214 by a browser. Each has a host of its own, or an address without a name.
fn with_many(name: &str) -> FakeDesktop {
    let mut mac = FakeDesktop::new(name, "allow * *\n", &[]);
    let line = |number: usize| {
        let app = if number < 214 { "Safari.app/Contents/MacOS/Safari" } else { "Notes.app/Contents/MacOS/Notes" };
        let host = if number == 300 { "-".to_string() } else { format!("host-{number}.example") };
        let path = if number == 301 { "/private/page" } else { "-" };
        let port = if number == 301 { 80 } else { 443 };
        let address = format!("7.7.{}.{}:{port}", number / 200, number % 200);
        let started_by = "/Users/ada/secret folder/sync.sh (/bin/bash) < /bin/zsh";
        let text =
            format!("2026-12-22 09:06:00|5|allow|/Applications/{app}|{started_by}|{host}|{address}|{path}|10|20");
        (1, text.replace('|', "\t").parse().unwrap())
    };
    mac.log = (0..787).map(line).collect();
    mac
}

/// Copies all connections of a page, after a look at them.
fn copy_for_ai(mac: &FakeDesktop, page: &str) {
    let pages = mac.pages();
    open(&pages, &link(page, "Copy for an AI…").unwrap());
    open(&pages, "doorman://window/?for-ai&copy");
}

/// The text on the page, as it goes to the clipboard.
fn preview(page: &str) -> String {
    let text = |part: &str| part.split_once('>').unwrap().1.split_once("</pre>").unwrap().0.to_string();
    let text: String = page.split("<pre").skip(1).map(text).collect();
    text.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// What they have read is what they copy, whatever connects meanwhile. Only that counts as exported.
#[test]
fn people_read_what_an_ai_gets_before_they_copy_it() {
    let mac = with_many("preview");
    let pages = mac.pages();
    let click = |page: &str, label: &str| open(&pages, &link(page, label).unwrap_or_else(|| panic!("{label}: {page}")));
    let list = open(&pages, "doorman://window/?connections&days=7");
    assert!(texts(&list).iter().any(|text| text.starts_with("300 shown · 787 matching")), "{list}");
    let page = click(&list, "Copy for an AI…");
    let words = texts(&page).join("|");
    assert!(words.contains("|787 rows|") && words.contains("program, started by, signed by, decision"), "{words}");
    assert!(words.contains("address, country, port, URL, connections"), "{words}");
    assert!(preview(&page).contains("Which connections are unusual") && preview(&page).contains("host-0.example"));

    let page = click(&page, "Hide web browsers");
    assert!(tag(&page, "Copy 573 rows").is_some() && !preview(&page).contains("Safari"), "{page}");
    let page = click(&page, "Remove paths and IP addresses");
    let text = preview(&page);
    let table = text.split_once("The connections:").unwrap().1;
    for part in ["/Applications", "/Users", "/bin", "secret", "7.7.", "http", "URL"] {
        assert!(!table.contains(part), "{part}: {table}");
    }
    assert!(text.contains("\nNotes,\"sync.sh, zsh\",,allow,,host-299.example,"), "{text}");
    let fields = texts(&page).into_iter().find(|text| text.contains("Each has: ")).unwrap();
    assert!(!fields.contains("URL") && !fields.contains("address"), "{fields}");

    let new =
        "2026-12-22 15:59:59|5|allow|/Applications/Notes.app/Contents/MacOS/Notes|-|new.example|7.7.9.9:443|-|1|1";
    mac.new_lines.borrow_mut().push(new.replace('|', "\t").parse().unwrap());
    assert!(!page.contains("data-live"), "it doesn't load again by itself");
    assert!(mac.copied.borrow().is_empty() && !mac.folder.join("exported").exists(), "nothing has happened until then");
    let page = click(&page, "Copy 573 rows");
    assert!(page.contains("Copied 573 rows. Paste them into a chat with an AI."), "{page}");
    assert_eq!((mac.copied.borrow().as_str(), preview(&page)), (text.as_str(), text.clone()));

    let list = click(&page, "Done");
    assert!(texts(&list).iter().any(|text| text.starts_with("300 shown · 788 matching")), "{list}");
    let new = open(&pages, "doorman://window/?connections&days=7&exported=no");
    assert!(texts(&new).iter().any(|text| text.starts_with("215 lines")), "the browser and the new one: {new}");
}

#[test]
fn someone_can_leave_the_clipboard_as_it_is() {
    let mac = with_many("preview-cancel");
    let pages = mac.pages();
    let address = "?connections=&days=7&search=host-2&browsers=no&sort=data&group=app";
    let list = open(&pages, &format!("doorman://window/{address}"));
    let page = open(&pages, &link(&list, "Copy for an AI…").unwrap());
    assert!(link(&page, "Hide web browsers").is_none(), "there are none: {page}");
    assert_eq!(link(&page, "Cancel").as_deref(), Some(address), "to the same selection");
    open(&pages, address);
    assert!(mac.copied.borrow().is_empty() && !mac.folder.join("exported").exists());
    let gone = mac.open("doorman://window/?for-ai&copy");
    assert!(gone.contains("There is nothing to copy any more.") && mac.copied.borrow().is_empty(), "{gone}");
    let nothing = mac.open("doorman://window/?connections&days=7&search=nothing&do=preview");
    assert!(nothing.contains("There are no connections to copy.") && link(&nothing, "Copy 0 rows").is_none());
}

/// Several profiles, each with as many times as someone wants. 2026-12-22 is a Tuesday.
#[test]
fn a_page_has_the_times_of_all_profiles() {
    let mac = FakeDesktop::new("schedule", "allow * *\n", &[]);
    let page = mac.click(&mac.open("doorman://window/"), "Schedule");
    assert!(page.contains("There are no times yet."), "{page}");
    for name in ["Travel", "Work"] {
        mac.open(&format!("doorman://window/?add={name}&kind=allow-list"));
    }

    let add = "doorman://window/?schedule&profile=Work&from=09:00&to=17:00";
    let page = mac.open(&format!("{add}&mon=on&tue=on"));
    assert!(mac.rules("Work").ends_with("\nuse mon tue 09:00-17:00\n"), "{}", mac.rules("Work"));
    assert_eq!(mac.questions.borrow()[2], "use the profile “Work” by itself, Monday and Tuesday, 09:00 to 17:00");
    let words = texts(&page).join("|");
    assert!(words.contains("|Work|Monday and Tuesday, 09:00 to 17:00|Now|Remove|"), "{words}");
    assert!(words.contains("It is time for Work, but someone has chosen Default. That stays until 17:00."), "{words}");
    mac.open("doorman://window/?profile=Work&use");
    let words = texts(&mac.open("doorman://window/?schedule")).join("|");
    assert!(words.contains("|Work is in use until 17:00.|"), "{words}");

    let page = mac.click(&page, "On a date");
    assert!(page.contains("type=\"datetime-local\"") && !page.contains("name=\"mon\""), "{page}");
    let journey = "doorman://window/?schedule&once&profile=Travel&from=2026-12-24T18:00";
    let page = mac.open(&format!("{journey}&to=2026-12-27T08:00"));
    mac.open(&format!("{add}&sat=on"));
    assert_eq!(mac.rules("Travel").matches("\nuse ").count() + mac.rules("Work").matches("\nuse ").count(), 3);
    let words = texts(&page).join("|");
    assert!(words.contains("|Travel|24 December 18:00 to 27 December 08:00|Remove|Work|"), "{words}");
    assert!(words.contains("If two times overlap, a date comes before the days of the week."), "{words}");
    let page = mac.click(&page, "Remove Travel, 24 December 18:00 to 27 December 08:00");
    assert!(!mac.rules("Travel").contains("use ") && !page.contains("27 December"), "{page}");

    for (wrong, problem) in [
        (add.to_string(), "Choose at least one day."),
        (format!("{journey}&to=2026-12-24T17:00"), "It has to end after it begins."),
        (format!("{journey}&to="), "Choose when it begins and when it ends."),
        (
            "doorman://window/?schedule&once&profile=Travel&from=2026-01-01T09:00&to=2026-01-01T10:00".into(),
            "over already",
        ),
    ] {
        assert!(mac.open(&wrong).contains(problem), "{wrong}");
    }
}

/// So one profile is enough for a schedule.
#[test]
fn doorman_can_be_off_at_set_times_too() {
    let mac = FakeDesktop::new("off-times", "allow * *\n", &[]);
    let page = mac.open("doorman://window/?schedule");
    assert_eq!(choice(&page, "Profile"), "Choose a profile…", "nobody has asked for time off yet");
    let last = "<option value=\"Default\">Default</option><option value=\"Off\">Turn Doorman off</option></select>";
    assert!(page.contains(last), "{page}");
    let page = mac.open("doorman://window/?schedule&profile=Off&tue=on&from=09:00&to=17:00");
    let question = "turn itself off, so that every app can connect, Tuesday, 09:00 to 17:00";
    assert_eq!(mac.questions.take(), [question]);
    let words = texts(&page).join("|");
    assert!(words.contains("|Off|Tuesday, 09:00 to 17:00|Now|Remove|"), "{words}");
    assert!(words.contains("It is time for Off, but someone has chosen Default. That stays until 17:00."), "{words}");

    let page = mac.open("doorman://window/?off&use");
    assert!(page.contains("It stays off until 17:00, or until you choose a profile again."), "{page}");
    let page = mac.click(&page, "schedule");
    assert!(texts(&page).contains(&"Doorman is off until 17:00.".into()), "{page}");
    assert_eq!(link(&mac.open("doorman://window/?menu"), "until 17:00").as_deref(), Some("open?schedule"));
    mac.open("doorman://window/?schedule&profile=Default&wed=on&from=09:00&to=17:00");
    let page = mac.click(&page, "Remove Off, Tuesday, 09:00 to 17:00");
    assert!(texts(&page).contains(&"Next: Default, tomorrow 09:00.".into()), "{page}");
    let page = mac.open("doorman://window/?off");
    let end = "It stays off until tomorrow 09:00, when it is time for Default, or until you choose a profile again.";
    assert!(page.contains(end), "{page}");
    let about_networks = "On the networks of a profile, Doorman turns itself on.".to_string();
    assert!(!texts(&page).contains(&about_networks));
    mac.open("doorman://window/?profile=Default&network=Home&router=a4:91:b1:00:11:22");
    assert!(texts(&mac.open("doorman://window/?off")).contains(&about_networks));
}

/// Otherwise nobody would know why another one is in use, and for how long.
/// It says when every app could connect. Until someone approves that, the schedule stays as it is.
#[test]
fn a_time_says_what_it_means_before_anybody_approves_it() {
    let mac = FakeDesktop::new("time-preview", "allow * *\n", &[]);
    mac.open("doorman://window/?add=Work&kind=allow-list");
    mac.questions.take();
    let every_day = "mon=on&tue=on&wed=on&thu=on&fri=on&sat=on&sun=on";
    for (fields, sentence, button) in [
        (
            "profile=Off&mon=on&tue=on&wed=on&thu=on&fri=on&from=09:00&to=17:00",
            "Every app can connect on weekdays from 09:00 to 17:00.",
            "Schedule time off…",
        ),
        (
            "profile=Work&sat=on&sun=on&from=22:00&to=06:00",
            "Doorman uses Work at weekends from 22:00 to 06:00.",
            "Schedule Work…",
        ),
        (
            &format!("profile=Off&{every_day}&from=00:00&to=00:00"),
            "Every app can connect every day, all day.",
            "Schedule time off…",
        ),
        (
            "profile=Work&mon=on&wed=on&from=09:00&to=12:30",
            "Doorman uses Work on Monday and Wednesday from 09:00 to 12:30.",
            "Schedule Work…",
        ),
        (
            "once=&profile=Off&from=2026-12-24T18:00&to=2026-12-27T08:00",
            "Every app can connect from 24 December 18:00 to 27 December 08:00.",
            "Schedule time off…",
        ),
        ("profile=Off&from=09:00&to=17:00", "Choose at least one day.", "Schedule time off…"),
        ("profile=&mon=on&from=09:00&to=17:00", "Choose a profile, or turn Doorman off at that time.", "Add…"),
    ] {
        let page = mac.open(&format!("doorman://window/?schedule=&preview=&{fields}"));
        assert!(texts(&page).contains(&sentence.into()) && tag(&page, button).is_some(), "{sentence}: {page}");
        assert!(!page.contains("role=\"alert\""), "nothing is wrong yet: {page}");
        let is_open = |name: &str| page.contains(&format!("name=\"{name}\" value=\"on\" checked"));
        assert_eq!(is_open("wed"), fields.contains("wed=on"), "what someone has filled in stays: {page}");
        let live = page.split_once("data-live=\"").unwrap().1.split_once('"').unwrap().0;
        assert!(live.contains("preview") && live.contains("profile="), "also when the page loads again: {live}");
        let cancel = if fields.contains("once") { "?schedule&once" } else { "?schedule" };
        assert_eq!(link(&page, "Cancel").as_deref(), Some(cancel));
        assert!(texts(&page).contains(&"There are no times yet.".into()) && mac.questions.borrow().is_empty());
    }
    mac.cancels.set(true);
    let page = mac.open("doorman://window/?schedule&profile=Off&mon=on&from=09:00&to=17:00");
    assert_eq!(mac.questions.borrow().len(), 1, "one approval for all of it");
    assert!(texts(&page).contains(&"There are no times yet.".into()), "{page}");
}

#[test]
fn the_menu_says_until_when_a_scheduled_profile_is_in_use() {
    let mac = FakeDesktop::new("until", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    mac.open("doorman://window/?add=Work&kind=allow-list");
    let menu = mac.open("doorman://window/?menu");
    assert!(link(&menu, "Schedule…").as_deref() == Some("open?schedule") && !menu.contains("until 17:00"), "{menu}");
    mac.open("doorman://window/?schedule&profile=Work&tue=on&from=09:00&to=17:00");
    assert!(!mac.open("doorman://window/?menu").contains("until 17:00"), "someone has chosen another one");
    mac.open("doorman://window/?profile=Work&use");
    let menu = mac.open("doorman://window/?menu");
    assert_eq!(link(&menu, "until 17:00").as_deref(), Some("open?schedule"), "{menu}");
}

/// Otherwise a time from 18:00 on would seem to end before it begins.
#[test]
fn midnight_ends_a_day_in_the_window_and_the_menu() {
    let mac = FakeDesktop::new("midnight", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    mac.open("doorman://window/?add=Work&kind=allow-list");
    let add = "doorman://window/?schedule&profile=Work";
    let page = mac.open(&format!("{add}&tue=on&from=09:00&to=00:00"));
    mac.open("doorman://window/?profile=Work&use");
    assert!(texts(&page).contains(&"Tuesday, 09:00 to 24:00".into()), "{page}");
    assert!(texts(&mac.open("doorman://window/?schedule")).contains(&"Work is in use until 24:00.".into()));
    assert_eq!(link(&mac.open("doorman://window/?menu"), "until 24:00").as_deref(), Some("open?schedule"));
    let page = mac.open(&format!("{add}&once&from=2026-12-22T09:00&to=2026-12-25T00:00"));
    assert!(texts(&page).contains(&"today 09:00 to 24 December 24:00".into()), "{page}");
    assert_eq!(link(&mac.open("doorman://window/?menu"), "until 24 December 24:00").as_deref(), Some("open?schedule"));
    let page = mac.click(&page, "Remove Work, today 09:00 to 24 December 24:00");
    mac.click(&page, "Remove Work, Tuesday, 09:00 to 24:00");
    assert!(!mac.rules("Work").contains("use "), "{}", mac.rules("Work"));

    let page = mac.open(&format!("{add}&sat=on&from=10:00&to=10:00"));
    assert!(page.contains("It begins and ends at the same time. For a whole day, choose 00:00 for both."), "{page}");
    let page = mac.open(&format!("{add}&sat=on&from=00:00&to=00:00"));
    assert!(texts(&page).contains(&"Saturday, all day".into()), "{page}");
}

#[test]
fn a_profile_can_have_a_data_limit() {
    let mac = FakeDesktop::new("limit", "allow * *\n", &["limit 400000000 500 MB a day"]);
    let save = "doorman://window/?profile=Default&limit&unit=GB&period=month&amount";
    let page = mac.open(&format!("{save}=1.5"));
    let limit = mac.current_limit().unwrap();
    assert_eq!((limit.bytes, limit.period, limit.until), (1_500_000_000, Period::Month, None));
    assert!(limit.from.is_some(), "it counts from now on: {}", mac.current_rules());
    assert_eq!(mac.questions.borrow()[0], "limit the profile “Default” to 1.5 GB a month");
    let words = texts(&page).join("|");
    assert!(words.contains("|Everything|400.0 MB used today · Renews on 1 January|1.5 GB a month|"), "{words}");
    assert!(mac.open(&format!("{save}=much")).contains("“much” isn’t an amount."));
    mac.click(&page, "Remove the limit for Everything");
    assert_eq!(mac.current_rules(), "allow * *\n");
}

/// Like a package of mobile data.
#[test]
fn a_data_limit_can_end() {
    let usage = "limit 120000000 1 GB from 2026-12-22 14:05 until 2026-12-23 14:05";
    let mac = FakeDesktop::new("limit-end", "allow * *\n", &[usage]);
    let save = "doorman://window/?profile=Default&limit&unit=GB&amount=1&period";
    let page = mac.open(&format!("{save}=total&number=24&span=h"));
    assert_eq!(mac.questions.borrow()[0], "limit the profile “Default” to 1 GB for 24 h");
    let limit = mac.current_limit().unwrap();
    assert_eq!((limit.bytes, limit.period), (1_000_000_000, Period::Total));
    assert_eq!(limit.from.unwrap().in_minutes(24 * 60), limit.until.unwrap());
    let words = texts(&page).join("|");
    assert!(words.contains("|Everything|120.0 MB used since 14:05 · Ends "), "{words}");

    mac.open(&format!("{save}=day&number=7&span=days"));
    let limit = mac.current_limit().unwrap();
    assert_eq!((limit.period, limit.until), (Period::Day, Some(limit.from.unwrap().in_minutes(7 * 24 * 60))));
    mac.open(&format!("{save}=day&number=&span=h"));
    assert_eq!(mac.current_limit().unwrap().until, None);
    assert!(mac.open(&format!("{save}=total&number=&span=h")).contains("Say after how many hours or days it ends."));
    let wrong = mac.open(&format!("{save}=total&number=0&span=h"));
    assert!(wrong.contains("“0 h” isn’t a time such as 24 h or 7 days."), "{wrong}");

    let old = "allow * *\nlimit 1 GB from 2026-12-20 14:05 until 2026-12-21 14:05\n";
    fs::write(mac.folder.join("doorman.rules"), old).unwrap();
    assert!(link(&mac.open("doorman://window/"), "Remove the limit for Everything").is_none(), "that one has ended");
}

/// Next to the one for everything, with the same choices.
#[test]
fn a_data_limit_can_be_for_one_site() {
    let usage = |used: u64| format!("limit site:youtube.com {used} 1 GB from 2026-12-22 14:05 until 2026-12-23 14:05");
    let mut mac = FakeDesktop::new("site-limit", "allow * *\nlimit 500 MB a day\n", &[&usage(120_000_000)]);
    let save = "doorman://window/?profile=Default&limit&unit=GB&amount=1&period=total&number=24&span=h&site";
    let page = mac.open(&format!("{save}=https://www.youtube.com/watch?v%3D1"));
    assert_eq!(mac.questions.borrow()[0], "limit YouTube in the profile “Default” to 1 GB for 24 h");
    let rules = mac.current_rules();
    assert!(rules.starts_with("allow * *\nlimit 500 MB a day\nlimit site:youtube.com 1 GB from "), "{rules}");
    let words = texts(&page).join("|");
    assert!(
        words.contains("|Everything|Renews at midnight|500 MB a day|Remove|YouTube|120.0 MB used since 14:05 · Ends "),
        "{words}"
    );
    assert!(mac.open(&format!("{save}=two+words")).contains("“two words” isn’t a site such as example.com."));

    for mode in ["simple", "advanced"] {
        mac.open(&format!("doorman://window/?mode={mode}"));
        let menu = texts(&mac.open("doorman://window/?menu"));
        assert!(menu.join("|").contains("|YouTube:|880.0 MB left|of 1 GB|Ends tomorrow at 14:05|"), "{mode}: {menu:?}");
    }
    mac.activity = usage(1_000_000_000).parse().ok();
    let menu = texts(&mac.open("doorman://window/?menu"));
    let reached = "YouTube has reached its limit of 1 GB. Doorman blocks it until tomorrow 14:05.";
    assert!(menu.contains(&reached.into()), "{menu:?}");
    mac.click(&page, "Remove the limit for YouTube");
    assert_eq!(mac.current_rules(), "allow * *\nlimit 500 MB a day\n");
}

/// Someone who sees that an app uses a lot can limit it from there.
#[test]
fn a_data_limit_can_be_for_one_app() {
    let mut mac = FakeDesktop::new("app-limit", "allow * *\n", &DATA);
    let page = mac.click(&mac.open("doorman://window/?data"), "Limit the data of Google Chrome");
    let form = page.split_once("name=\"amount\"").unwrap().1.split_once("</form>").unwrap().0;
    let chosen = "<option value=\"/Applications/Google Chrome.app\" selected>Google Chrome</option>";
    assert!(form.contains(chosen) && mac.questions.borrow().is_empty(), "nothing has changed yet: {form}");

    let save = "doorman://window/?profile=Default&unit=GB&amount=1&period=day&number=&span=h";
    let page = mac.open(&format!("{save}&app=/Applications/Google Chrome.app&site="));
    let rules = mac.current_rules();
    assert!(rules.starts_with("allow * *\nlimit /Applications/Google Chrome.app * 1 GB a day from "), "{rules}");
    assert_eq!(mac.questions.borrow()[0], "limit the app Google Chrome in the profile “Default” to 1 GB a day");
    assert!(
        texts(&page).join("|").contains("|Google Chrome|Renews at midnight|1 GB a day|Remove|"),
        "{:?}",
        texts(&page)
    );
    mac.open(&format!("{save}&app=/Applications/Google Chrome.app&site=https://www.youtube.com/"));
    mac.open(&format!("{save}&app=*&site=youtube.com"));
    let rules: Rules = mac.current_rules().parse().unwrap();
    let parts: Vec<String> = rules.limits().map(|(part, _)| part.to_string()).collect();
    let chrome = "/Applications/Google Chrome.app";
    assert_eq!(parts, [format!("{chrome} *"), format!("{chrome} site:youtube.com"), "site:youtube.com".into()]);

    mac.activity = format!("limit {chrome} * 210300000 1 GB a day\n{}", DATA.join("\n")).parse().ok();
    for mode in ["simple", "advanced"] {
        mac.open(&format!("doorman://window/?mode={mode}"));
        let menu = texts(&mac.open("doorman://window/?menu"));
        assert!(
            menu.join("|").contains("|Google Chrome:|789.7 MB left|of 1 GB|Renews at midnight|"),
            "{mode}: {menu:?}"
        );
    }
    let page = mac.click(&mac.open("doorman://window/"), "Remove the limit for YouTube in Google Chrome");
    mac.click(&page, "Remove the limit for Google Chrome");
    assert!(mac.current_rules().starts_with("allow * *\nlimit site:youtube.com 1 GB a day from "));
}

/// Otherwise nobody would know which of the two counts.
#[test]
fn what_someone_adds_twice_is_there_once() {
    let mac = FakeDesktop::new("twice", "allow * *\n", &["allow /usr/bin/curl www.example.com:443"]);
    let add = |fields: &str| mac.open(&format!("doorman://window/?profile=Default&{fields}"));
    for (site, speed) in [("example.com", 2), ("www.example.com", 5), ("https://www.example.com/a?b=1", 3)] {
        add(&format!("slow&to={site}&speed={speed}"));
    }
    assert_eq!(mac.current_rules(), "allow * *\nslow * site:example.com to 3 Mbit/s\n");
    let menu = mac.open("doorman://window/?menu");
    mac.click(&from(&menu, "All of example.com"), "For every app");
    let rules = "allow * *\nslow * site:example.com to 3 Mbit/s\nblock * site:example.com\n";
    assert_eq!(mac.current_rules(), rules, "the menu means the same by it, and other settings stay");

    fs::write(mac.folder.join("doorman.rules"), "allow * *\n").unwrap();
    for (site, amount) in [("youtube.com", 1), ("YouTube", 2), ("https://www.youtube.com/watch?v=1", 3)] {
        add(&format!("limit&unit=GB&amount={amount}&period=day&number=&span=h&site={site}"));
    }
    let rules = mac.current_rules();
    assert!(rules.starts_with("allow * *\nlimit site:youtube.com 3 GB a day from "), "{rules}");
    assert_eq!(rules.lines().count(), 2, "{rules}");

    fs::write(mac.folder.join("doorman.rules"), "allow * *\n").unwrap();
    for speed in [2, 5] {
        add(&format!("slow&app=/usr/bin/curl&speed={speed}"));
    }
    for set in ["block", "allow", "block"] {
        add(&format!("app=/usr/bin/curl&to=*&set={set}"));
    }
    assert_eq!(mac.current_rules(), "allow * *\nslow /usr/bin/curl * to 5 Mbit/s\nblock /usr/bin/curl *\n");
}

/// The addresses of a site change over time, so people can add what is missing, and leave out what is too much.
#[test]
fn the_streaming_sites_have_a_page() {
    let mac = FakeDesktop::new("streaming", "allow * *\n", &BROWSER);
    let page = mac.click(&mac.open("doorman://window/"), "Streaming sites");
    assert_eq!((state(&page, "YouTube"), state(&page, "*.googlevideo.com")), ("true", "true"));
    assert!(texts(&page).contains(&"1 address".into()) && texts(&page).contains(&"2 addresses".into()), "{page}");
    assert!(link(&page, "Reset to Doorman’s own list").is_none(), "nothing has changed");

    let page = mac.click(&page, "*.cdninstagram.com");
    assert_eq!((state(&page, "Instagram"), state(&page, "*.cdninstagram.com")), ("true", "false"));
    let addresses = page.split_once("aria-label=\"Instagram\"").unwrap().1.split_once("*.cdninstagram.com").unwrap().0;
    assert!(addresses.contains("<details open") && page.matches("<details open").count() == 1, "for the next click");
    assert!(texts(&page).contains(&"1 of 2 addresses".into()), "{page}");
    let page = mac.click(&page, "YouTube");
    assert_eq!((state(&page, "YouTube"), state(&page, "*.googlevideo.com")), ("false", "false"));
    let purpose = "no longer slow down the videos of “YouTube”";
    assert_eq!(mac.questions.borrow().last().unwrap(), purpose);

    let page = mac.open("doorman://window/?streaming&add=https://live.peotv.example/watch&site=Peo+TV");
    assert_eq!(state(&page, "*.live.peotv.example"), "true");
    let page = mac.click(&page, "Delete *.live.peotv.example");
    assert!(!page.contains("peotv"), "{page}");
    let mistake = mac.open("doorman://window/?streaming&add=*.com&site=Peo+TV");
    assert!(mistake.contains("“*.com” isn’t an address such as *.example.com."), "{mistake}");

    let words = texts(&page);
    let suggested = words.windows(2).any(|part| part == ["*.www.facebook.com", "Facebook, 60.0 MB this month"]);
    assert!(suggested && !words.contains(&"static*.fbcdn.net".into()), "that one is too small: {page}");
    let page = mac.click(&page, "Add *.www.facebook.com");
    assert_eq!(state(&page, "*.www.facebook.com"), "true");
    assert!(!page.contains("this month"), "there is nothing left to suggest: {page}");
    let page = mac.click(&page, "Reset to Doorman’s own list");
    assert_eq!(state(&page, "YouTube"), "true");
    assert!(tag(&page, "*.www.facebook.com").is_none() && tag(&page, "Add *.www.facebook.com").is_some(), "{page}");
}

#[test]
fn the_videos_of_all_streaming_sites_can_have_a_quality() {
    let mac = FakeDesktop::new("streaming-speed", "allow * *\n", &[]);
    let page = mac.open("doorman://window/?streaming&quality=1.1+Mbit/s");
    assert_eq!(mac.current_rules(), "allow * *\nslow streaming to 1.1 Mbit/s\n");
    assert_eq!(mac.questions.borrow()[0], "slow down the videos of all streaming sites to 1.1 Mbit/s");
    assert_eq!(choice(&page, "Video quality"), "About 480p, up to 0.5 GB an hour");
    fs::write(mac.folder.join("doorman.rules"), "allow * *\nslow streaming to 3.3 Mbit/s\n").unwrap();
    let page = mac.open("doorman://window/?streaming");
    assert_eq!(choice(&page, "Video quality"), "3.3 Mbit/s", "someone has chosen that in Terminal");
    let page = mac.open("doorman://window/?streaming&quality=never");
    assert_eq!((mac.current_rules().as_str(), choice(&page, "Video quality")), ("allow * *\n", "Full"));
}

/// Videos have a quality, and any other site a speed.
/// Such as in the one for mobile data, before a journey.
#[test]
fn the_videos_can_have_a_quality_in_another_profile() {
    let mac = FakeDesktop::new("other-quality", "allow * *\n", &DATA);
    mac.open("doorman://window/?add=Travel&kind=block-list");
    let page = mac.open("doorman://window/?profile=Travel&slow&site=&quality=1.1+Mbit%2Fs");
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert!(mac.rules("Travel").contains("slow streaming to 1.1 Mbit/s"), "{}", mac.rules("Travel"));
    mac.open("doorman://window/?profile=Travel&fast&to=streaming");
    assert!(!mac.rules("Travel").contains("slow"), "{}", mac.rules("Travel"));
    assert!(!mac.current_rules().contains("slow"));
}

#[test]
fn a_streaming_site_can_have_a_quality_of_its_own() {
    let mac = FakeDesktop::new("quality", "allow * *\n", &[]);
    let save = "doorman://window/?profile=Default&slow";
    assert_eq!(
        choice(&mac.open("doorman://window/"), "Video quality"),
        "About 480p, up to 0.5 GB an hour",
        "a good one"
    );
    let page = mac.open(&format!("{save}&site=YouTube&quality=1.1+Mbit/s"));
    assert_eq!(mac.current_rules(), "allow * *\nslow * *.googlevideo.com to 1.1 Mbit/s\n");
    let purpose = "slow down every app at *.googlevideo.com to 1.1 Mbit/s";
    assert_eq!(mac.questions.borrow()[0], purpose);
    assert!(texts(&page).join("|").contains("|YouTube|About 480p|up to 0.5 GB an hour|"), "{:?}", texts(&page));

    let page = mac.open(&format!("{save}&site=Instagram&quality=0.7+Mbit/s"));
    let both = "slow * *.cdninstagram.com to 0.7 Mbit/s\nslow * instagram*.fbcdn.net to 0.7 Mbit/s\n";
    assert!(mac.current_rules().ends_with(both), "{}", mac.current_rules());
    assert_eq!(texts(&page).join("|").matches("|Instagram|About 360p|").count(), 1, "one line for the site: {page}");
    let page = mac.click(&page, "Remove the quality of Instagram");
    assert!(!mac.current_rules().contains("instagram") && mac.current_rules().contains("googlevideo"), "{page}");
    let page = mac.open(&format!("{save}&site=&quality=1.1+Mbit/s"));
    assert!(mac.current_rules().contains("\nslow streaming to 1.1 Mbit/s\n"), "{}", mac.current_rules());
    let page = mac.click(&page, "Remove the quality of All streaming sites");
    assert!(!mac.current_rules().contains("streaming"), "{page}");
}

#[test]
fn any_other_site_can_have_a_speed() {
    let mac = FakeDesktop::new("other-speed", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    let save = "doorman://window/?profile=Default&slow";
    mac.open(&format!("{save}&to=https://example.com/a&speed=3.3"));
    let page = mac.open(&format!("{save}&to=facebook.com&speed=2"));
    let expected = "allow * *\nslow * site:example.com to 3.3 Mbit/s\nslow * site:facebook.com to 2 Mbit/s\n";
    assert_eq!(mac.current_rules(), expected);
    let words = texts(&page).join("|");
    assert!(words.contains("|example.com|3.3 Mbit/s|") && words.contains("|Facebook|2 Mbit/s|"), "{words}");
    mac.click(&page, "Remove the limit for Facebook");
    assert!(!mac.current_rules().contains("facebook"));
    for (fields, problem) in [
        ("&to=two+words&speed=2", "“two words” isn’t a site such as example.com."),
        ("&to=m%C3%BCnchen.de&speed=2", "“münchen.de” has other letters than a to z. Write its xn-- form"),
        ("&to=-example-.com&speed=2", "There can’t be a host site:-example-.com. Write a name such as example.com"),
        ("&to=&speed=2", "Say which site."),
        ("&to=example.com&speed=fast", "“fast” isn’t a speed such as 2.5."),
    ] {
        assert!(mac.open(&format!("{save}{fields}")).contains(problem), "{problem}");
    }

    let menu = mac.open("doorman://window/?menu&app=/usr/bin/curl&to=example.com&speed=3.3");
    assert!(mac.current_rules().ends_with("slow /usr/bin/curl example.com to 3.3 Mbit/s\n"), "{}", mac.current_rules());
    assert!(menu.contains("value=\"3.3\""), "{menu}");
    assert!(!mac.click(&from(&menu, "example.com"), "2.5").contains("value=\"3.3\""));
    assert!(mac.open("doorman://window/?menu&app=/usr/bin/curl&to=example.com&speed=0").contains("“0” isn’t a speed"));
}

#[test]
fn people_can_choose_the_theme() {
    let mac = FakeDesktop::new("theme", "allow * *\n", &DATA);
    let page = mac.open("doorman://window/?settings");
    let like = for_this_system("Like the Mac");
    assert_eq!((state(&page, &like), state(&page, "Dark")), ("true", "false"));
    let page = mac.click(&page, "Dark");
    assert_eq!((state(&page, &like), state(&page, "Dark")), ("false", "true"));
    assert!(fs::read_to_string(mac.folder.join("settings")).unwrap().contains("\ntheme dark\n"));
    assert_eq!(state(&mac.click(&page, "Reset these settings"), &like), "true");
    assert!(mac.questions.borrow().is_empty(), "it needs no password");
}

/// The names of all choices for old data that apply.
fn chosen(page: &str) -> Vec<String> {
    let choices = page.split_once("id=\"log\"").unwrap().1.split_once("<h2").unwrap().0;
    let names = choices.split("role=\"radio\" aria-checked=\"true\"").skip(1);
    names.map(|rest| rest.split_once('>').unwrap().1.split('<').next().unwrap().to_string()).collect()
}

/// People choose one of them: by time, by size, or never.
#[test]
fn the_window_limits_the_log() {
    let mac = FakeDesktop::new("keep-log", "allow * *\n", &DATA);
    let page = mac.open("doorman://window/?settings");
    assert_eq!(chosen(&page), ["By time", "30 days"]);
    let state = "The log has 12.3 MB now. The oldest connections are from 1 December. They are deleted on 31 December.";
    assert!(page.contains(state) && page.contains("The log never gets larger than 10 GB."), "{page}");
    assert!(page.contains("doorman keep-log 60 days"), "Terminal takes any other time: {page}");
    let page = mac.click(&page, "7 days");
    assert_eq!(chosen(&page), ["By time", "7 days"]);
    let question = mac.questions.take();
    assert_eq!(
        question,
        ["delete connections from its log after 7 days. That deletes those from 1 to 15 December now"]
    );
    let page = mac.click(&page, "By size");
    assert_eq!(chosen(&page), ["By size", "100 MB"]);
    assert!(page.contains("so it is 12% full") && page.contains("Nothing stays longer than 1 year."), "{page}");
    assert_eq!(chosen(&mac.click(&page, "10 GB")), ["By size", "10 GB"]);
    assert_eq!(chosen(&mac.click(&page, "By time")), ["By time", "30 days"]);

    for (limit, kind) in [("5 years", "By time"), ("50 GB", "By size")] {
        LogLimit::change(&mac.folder.join("doorman.rules"), limit.parse().unwrap()).unwrap(); // in Terminal
        let page = mac.open("doorman://window/?settings");
        assert_eq!(chosen(&page), [kind, limit], "next to the ready choices");
        assert!(!page.contains("The log never gets") && !page.contains("Nothing stays longer"), "it counts alone");
    }
    mac.questions.take();
    mac.click(&mac.open("doorman://window/?settings"), "50 GB");
    assert!(mac.questions.borrow().is_empty(), "that is the choice already");

    fs::write(mac.folder.join("doorman.keep-log"), "30 days\n100 MB\n").unwrap(); // from version 0.7.2
    let page = mac.open("doorman://window/?settings");
    assert_eq!(chosen(&page), ["By time", "30 days"]);
    assert!(page.contains("The log never gets larger than 100 MB."), "an update changes nothing: {page}");
    let page = mac.click(&page, "30 days");
    assert!(page.contains("The log never gets larger than 10 GB."), "until someone chooses again: {page}");
}

/// Whoever keeps everything has read what that means.
#[test]
fn the_window_warns_before_it_keeps_everything() {
    let mac = FakeDesktop::new("keep-everything", "allow * *\n", &DATA);
    let page = mac.click(&mac.open("doorman://window/?settings"), "Never");
    let warning = "The log then grows without end and can take a lot of disk space. It has 12.3 MB now.";
    assert!(page.contains("role=\"alertdialog\"") && page.contains(warning), "{page}");
    assert!(mac.questions.borrow().is_empty() && chosen(&page) == ["By time", "30 days"], "nothing has happened yet");
    let live = page.split_once(" data-live=\"").unwrap().1.split_once('"').unwrap().0.replace("&amp;", "&");
    assert!(mac.open(&format!("doorman://window/{live}")).contains(warning), "it stays while someone reads it");
    let cancelled = mac.click(&page, "Cancel");
    assert!(!cancelled.contains("alertdialog") && chosen(&cancelled) == ["By time", "30 days"], "{cancelled}");

    let page = mac.click(&page, "Keep everything");
    assert_eq!(chosen(&page), ["Never"]);
    assert!(!page.contains("alertdialog"), "{page}");
    let short = "Nothing is deleted. The log grows without end and can take a lot of disk space.";
    assert!(page.contains(short) && page.contains("The log has 12.3 MB now."), "{page}");
    let expected = "keep all connections and the data use of all apps and sites forever. \
        The log then grows without end and can take a lot of disk space. It has 12.3 MB now";
    assert_eq!(mac.questions.take(), [expected]);
    mac.click(&page, "Never");
    assert!(mac.questions.borrow().is_empty() && !mac.click(&page, "Never").contains("alertdialog"));
    assert_eq!(chosen(&mac.click(&page, "Reset these settings")), ["By time", "30 days"]);
}

/// A notification leads here, a day before connections go.
#[test]
fn the_settings_lead_to_the_oldest_connections() {
    let mac = FakeDesktop::new("oldest", "allow * *\n", &DATA);
    for mode in ["simple", "advanced"] {
        mac.open(&format!("doorman://window/?mode={mode}"));
        let page = mac.open("doorman://window/?settings");
        let expected = "?mode=advanced&connections&from=2026-12-01&to=2026-12-07";
        assert_eq!(link(&page, "Look at the oldest ones, or save them…").as_deref(), Some(expected), "{page}");
    }
}

#[test]
fn the_settings_can_be_reset() {
    let mac = FakeDesktop::new("reset-settings", "allow * *\n", &DATA);
    let page = mac.open("doorman://window/?settings");
    let page = mac.click(&mac.click(&page, "MB/s"), "This month");
    let page = mac.click(&page, "Reset these settings");
    assert_eq!((state(&page, "Mbit/s"), state(&page, "Today")), ("true", "true"));
    assert!(mac.questions.borrow().is_empty(), "these need no password");

    let page = mac.click(&page, "500 MB");
    let page = mac.click(&page, "Reset these settings");
    assert_eq!(chosen(&page), ["By time", "30 days"]);
    assert_eq!(mac.questions.borrow().len(), 2, "the limit of the log is for the whole Mac");
    assert!(page.contains("data-mode=\"advanced\""), "that isn't on this page: {page}");
    mac.click(&page, "Reset these settings");
    assert_eq!(mac.questions.borrow().len(), 2, "nothing is left to reset");
}

/// Whoever cancels keeps everything, also what needs no approval.
#[test]
fn the_whole_app_can_be_reset() {
    let mac = FakeDesktop::new("reset-app", "block * *\n", &DATA);
    let page = mac.open("doorman://window/?settings&speeds=MB%2Fs");
    let exported = mac.folder.join("exported");
    fs::write(&exported, "0123456789abcdef\n").unwrap();
    mac.cancels.set(true);
    let page = mac.click(&page, "Reset everything");
    assert_eq!((state(&page, "MB/s"), mac.current_rules().as_str()), ("true", "block * *\n"));
    assert!(exported.exists() && page.contains(">Cancelled. Nothing has changed.<"), "{page}");
    mac.cancels.set(false);

    let first_rules = include_str!("../Resources/doorman.rules");
    let page = mac.click(&page, "Reset the rules");
    assert!(page.contains("Every app can connect now.") && mac.current_rules() == first_rules, "{page}");
    assert!(exported.exists() && state(&page, "MB/s") == "true", "the rest stays");
    let page = mac.click(&page, "Delete the history");
    assert!(page.contains("The log and the data use are empty now.") && !exported.exists(), "{page}");
    let page = mac.click(&page, "Reset everything");
    assert_eq!(fs::read_to_string(mac.folder.join("settings")).unwrap(), Settings::default().to_string());
    assert!(page.contains("Doorman is as on the first day."), "{page}");
    assert_eq!(mac.questions.borrow().len(), 4);
}

/// A file on its way to another Mac says a lot about someone.
#[test]
fn the_state_can_be_saved_to_a_file() {
    let mac = FakeDesktop::new("save-state", "allow * *\nblock /usr/bin/env a.com\n", &DATA);
    for mode in ["simple", "advanced"] {
        mac.open(&format!("doorman://window/?mode={mode}"));
        let page = mac.open("doorman://window/?settings");
        let warning = "The file shows which apps and sites you use, so keep it private.";
        assert_eq!(page.matches(warning).count(), 1, "before someone saves it: {page}");
        mac.cancels.set(true);
        assert!(!mac.click(&page, "Save to a file…").contains("Saved."));
        mac.cancels.set(false);
        let page = mac.click(&page, "Save to a file…");
        assert!(page.contains(&format!("Saved. {warning}")), "{page}");
        let (name, text) = mac.saved.take().remove(0);
        assert_eq!(name, "Doorman 2026-12-22.txt");
        let state = Snapshot::of(&mac.folder.join("doorman.rules"), Some(Settings::load(&mac.folder)), state_time());
        assert_eq!(text.parse::<Snapshot>().unwrap(), state.unwrap());
    }
    assert!(mac.questions.borrow().is_empty(), "it changes nothing");
    fs::write(mac.folder.join("doorman.rules"), "alow * *\n").unwrap();
    let page = mac.open("doorman://window/?mode=simple&settings&state=save");
    assert!(page.contains("line 1: expected") && mac.saved.borrow().is_empty(), "nobody could load it: {page}");
}

/// As of the tests' Mac.
fn state_time() -> Moment {
    "2026-12-22 16:00:00".parse().unwrap()
}

/// First the page says what changes, and then macOS asks.
#[test]
fn a_state_can_be_loaded_and_taken_back() {
    let source = FakeDesktop::new("load-source", "allow * *\nblock /usr/bin/env a.com\n", &DATA);
    source.open("doorman://window/?settings&theme=dark&state=save");
    let mut mac = FakeDesktop::simple("load-state", "block * *\n", &DATA);
    mac.file = Some(source.saved.take().remove(0).1);
    let first = Settings::load(&mac.folder);
    let pages = mac.pages();
    let click =
        |page: &str, label: &str| open(&pages, &link(page, label).unwrap_or_else(|| panic!("no {label}: {page}")));
    let page = click(&mac.open("doorman://window/?settings"), "Load from a file…");
    for text in [
        "role=\"alertdialog\"",
        "Load the state from today 16:00?",
        "Doorman saves what is there now, so you can go back.",
        "<li>let every app without a rule connect in the profile “Default”</li>",
        "<li>block env (/usr/bin/env) at a.com, in the profile “Default”</li>",
        "<li>use the dark theme</li>",
    ] {
        assert!(page.contains(text), "{text} in {page}");
    }
    assert!(!page.contains(" data-live="), "it waits for an answer");
    assert!(mac.questions.borrow().is_empty() && mac.current_rules() == "block * *\n", "nothing has happened yet");
    let cancelled = click(&page, "Cancel");
    assert!(!cancelled.contains("alertdialog") && !cancelled.contains("Go back…"), "{cancelled}");

    mac.cancels.set(true);
    let refused = click(&click(&cancelled, "Load from a file…"), "Load…");
    assert_eq!((mac.questions.take().len(), mac.current_rules().as_str()), (1, "block * *\n"));
    assert!(refused.contains(">Cancelled. Nothing has changed.<") && !refused.contains("alertdialog"), "{refused}");
    mac.cancels.set(false);
    let page = click(&click(&refused, "Load from a file…"), "Load…");
    let questions = mac.questions.take();
    assert!(
        questions[0].starts_with("load the state from today 16:00, with these 4 changes:\n1. let"),
        "{questions:?}"
    );
    assert_eq!((questions.len(), mac.current_rules()), (1, source.current_rules()));
    assert!(page.contains("Doorman is set up like that now. You can go back below."), "{page}");
    assert_eq!((state(&page, "Dark"), page.contains("data-mode=\"advanced\"")), ("true", true), "the settings too");
    assert!(!mac.folder.join("state.txt").exists());

    let page = click(&page, "Go back to the state until today 16:00");
    assert!(page.contains("<li>block every app without a rule in the profile “Default”</li>"), "{page}");
    click(&page, "Load…");
    assert_eq!((mac.current_rules().as_str(), Settings::load(&mac.folder)), ("block * *\n", first));
}

#[test]
fn a_file_of_another_kind_changes_nothing() {
    let mut mac = FakeDesktop::new("load-other", "allow * *\n", &DATA);
    mac.open("doorman://window/?settings&state=save");
    let own = mac.saved.take().remove(0).1;
    mac.file = Some("ads.example.com\n".to_string());
    let page = mac.click(&mac.open("doorman://window/?settings"), "Load from a file…");
    assert!(page.contains("role=\"alert\">This is a block list, not a saved state of Doorman."), "{page}");
    assert!(!page.contains("alertdialog"));
    mac.file = Some(own.replace("\nend\n", ""));
    let page = mac.click(&page, "Load from a file…");
    assert!(page.contains("This file isn’t complete, because its end is missing."), "{page}");
    mac.file = None; // cancelled
    assert!(!mac.click(&page, "Load from a file…").contains("role=\"alert\""));

    mac.file = Some(own.clone());
    let page = mac.click(&page, "Load from a file…");
    assert!(page.contains("Doorman is already set up like this, so there is nothing to load."), "{page}");
    let page = mac.open("doorman://window/?blocklists&import=file");
    assert!(page.contains("This is a saved state of Doorman, not a block list. Load it under Settings"), "{page}");
    mac.clipboard = Some(own);
    assert!(mac.open("doorman://window/?blocklists&import=clipboard").contains("not a block list"));
    assert!(mac.questions.borrow().is_empty());
}

/// Except for the history, which no file has.
#[test]
fn people_can_go_back_after_a_reset() {
    let mac = FakeDesktop::new("undo-reset", "block * *\n", &DATA);
    let go_back = "Go back to the state until today 16:00";
    let pages = mac.pages();
    let click =
        |page: &str, label: &str| open(&pages, &link(page, label).unwrap_or_else(|| panic!("no {label}: {page}")));
    let page = mac.open("doorman://window/?settings&theme=dark");
    assert_eq!(link(&page, go_back), None);
    let page = click(&page, "Reset these settings");
    let like = for_this_system("Like the Mac");
    assert_eq!(state(&page, &like), "true");
    let page = click(&click(&page, go_back), "Load…");
    assert_eq!(state(&page, "Dark"), "true", "{page}");
    assert_eq!(mac.questions.take(), ["load the state from today 16:00, with this change:\n1. use the dark theme"]);

    let page = click(&page, "Reset the rules");
    assert_ne!(mac.current_rules(), "block * *\n");
    let page = click(&click(&page, go_back), "Load…");
    assert_eq!(mac.current_rules(), "block * *\n");
    let count = page.matches(go_back).count();
    let page = click(&page, "Delete the history");
    assert_eq!(page.matches(go_back).count(), count);
}

/// Whoever has scrolled down to the button wouldn't see it at the top.
#[test]
fn the_answer_to_a_click_is_where_the_button_is() {
    let mut mac = FakeDesktop::new("answer-place", "block * *\n", &DATA);
    mac.file = Some("ads.example.com\n".to_string());
    for (button, heading, answer) in [
        ("Save to a file…", "Save and load", "role=\"status\""),
        ("Load from a file…", "Save and load", "role=\"alert\""),
        ("Reset the rules", "Reset", "role=\"status\""),
    ] {
        let page = mac.click(&mac.open("doorman://window/?settings"), button);
        let (before, after) = page.split_once(&format!(">{heading}</h2>")).unwrap();
        assert!(!before.contains(answer) && after.contains(answer), "{button}: {page}");
        let place = after.find(answer).unwrap();
        assert!(place < after.find("<div").unwrap().min(after.find("<ul").unwrap()), "right below the heading: {page}");
        let address = link(&page, button).unwrap();
        assert!(!address.contains('#'), "with that, a second click would only scroll: {address}");
    }
    let page = mac.open("doorman://window/?settings&theme=blue");
    assert!(page.find("role=\"alert\"").unwrap() < page.find(">Theme</h2>").unwrap(), "{page}");
}

/// The same app can be elsewhere on another Mac.
#[test]
fn the_page_says_which_apps_are_missing() {
    let mut mac = FakeDesktop::new("load-missing", "allow * *\n", &DATA);
    mac.open("doorman://window/?settings&state=save");
    let text = mac.saved.take().remove(0).1;
    mac.file = Some(text.replace("allow * *", "allow * *\n    block /Users/anna/Tool.app *"));
    let page = mac.click(&mac.open("doorman://window/?settings"), "Load from a file…");
    assert!(page.contains("There is no app at /Users/anna/Tool.app yet, so check the path."), "{page}");
}

#[test]
fn speeds_can_be_in_bytes() {
    let mut mac = FakeDesktop::new("bytes", "allow * *\nslow * *.a.com to 4 Mbit/s\n", &DATA);
    let line = "2026-12-22 09:06:00|0|allow|/usr/bin/curl|-|b.example|1.2.3.4:443|-|5|1500000|-|-|1500000,900000,300000,150000|-|1";
    mac.log = vec![(1, line.replace('|', "\t").parse().unwrap())];
    let page = mac.click(&mac.open("doorman://window/"), "Settings");
    assert_eq!((state(&page, "Mbit/s"), state(&page, "MB/s")), ("true", "false"));
    let page = mac.click(&page, "MB/s");
    assert_eq!((state(&page, "Mbit/s"), state(&page, "MB/s")), ("false", "true"));
    assert!(mac.questions.borrow().is_empty(), "it needs no password");

    let has = |page: &str, words: &[&str]| words.iter().all(|word| page.contains(word));
    assert!(has(&mac.open("doorman://window/?data"), &["210.3 MB today, 1.1 MB/s now", ">1.1 MB/s<"]));
    assert!(has(&mac.open("doorman://window/?menu"), &["1.1 MB/s</span> · 210.3 MB today"]));
    let connections = mac.open("doorman://window/?connections&days=1&faster=1.4");
    assert!(has(&connections, &["1.5 MB/s", "value=\"1.4\"", "</form></div></details>"]), "{connections}");
    let profile = mac.click(&connections, "Pause large downloads of curl at b.example");
    let expected = ["0.5 MB/s", " MB/s</label>"];
    assert!(has(&profile, &expected), "{profile}");
    mac.open("doorman://window/?profile=Default&slow&to=c.example&speed=0.125");
    mac.open("doorman://window/?menu&app=/usr/bin/curl&to=b.example&speed=0.5");
    let rules = mac.current_rules();
    assert!(has(&rules, &["c.example to 1 Mbit/s", "b.example to 4 Mbit/s"]), "{rules}");
}

#[test]
fn the_menu_shows_the_data_that_someone_wants() {
    let mac = FakeDesktop::new("menu-data", "allow * *\n", &DATA);
    let menu = mac.open("doorman://window/?menu");
    assert!(menu.contains("210.3 MB today") && !menu.contains("Dropbox"), "{menu}");
    let menu = mac.click(&menu, "Show the data of this month");
    assert!(menu.contains("3.00 GB this month") && menu.contains("4.25 GB"), "{menu}");
    let dropbox = menu.find("Dropbox").unwrap();
    assert!(dropbox < menu.find("Google Chrome").unwrap(), "the app with the most comes first");
    let menu = mac.click(&menu, "Show the data of this session");
    assert!(menu.contains("7.0 MB this session") && !menu.contains("Google Chrome"), "{menu}");
    let menu = mac.click(&menu, "Show the data of today");
    assert!(menu.contains("210.3 MB today"), "{menu}");
    let settings = mac.click(&mac.open("doorman://window/?settings"), "This month");
    assert_eq!(state(&settings, "This month"), "true");
    assert!(mac.open("doorman://window/?menu").contains("this month"));
}

const BROWSER: [&str; 8] = [
    "used 1100000 5000000 268400000 268400000 /Applications/Web Browser.app",
    "at www.facebook.com 20000 0 60000000 60000000 /Applications/Web Browser.app",
    "at static.xx.fbcdn.net 80000 0 8000000 8000000 /Applications/Web Browser.app",
    "at rr3---sn-a.googlevideo.com 1000000 5000000 200000000 200000000 /Applications/Web Browser.app",
    "at 203.0.113.7 0 0 400000 400000 /Applications/Web Browser.app",
    "allow /Applications/Web Browser.app chatgpt.com:443",
    "block /Applications/Web Browser.app ads.example.com:443",
    "allow /Applications/Web Browser.app static.xx.fbcdn.net:443",
];

/// If something uses the network a lot, people want to know what it is.
#[test]
fn the_menu_says_which_site_uses_the_network() {
    let mac = FakeDesktop::new("busy", "allow * *\nblock * ads.example.com\n", &BROWSER);
    let menu = mac.open("doorman://window/?menu");
    let texts = texts(&menu);
    let position =
        |text: &str| texts.iter().position(|other| other == text).unwrap_or_else(|| panic!("{text}: {menu}"));
    assert_eq!(position("8.0 Mbit/s · YouTube") + 1, position("· 268.4 MB today"), "in one line");
    let order = ["YouTube", "200.0 MB · 8.0 Mbit/s", "Facebook", "68.0 MB · 0.80 Mbit/s", "ChatGPT", "example.com"];
    assert!(order.map(position).is_sorted(), "the one with the most comes first: {menu}");
    assert!(["www.facebook.com", "60.0 MB · 0.16 Mbit/s", "static.xx.fbcdn.net"].map(position).is_sorted());
    assert_eq!(menu.matches("class=\"busy\"").count(), 3, "the app, YouTube and its host: {menu}");
    position("400 KB");
    let menu = mac.click(&menu, "Show the data of this month");
    let menu = mac.click(&menu, "Show the data of this session");
    assert!(!menu.contains("68.0 MB") && menu.contains("5.0 MB · 8.0 Mbit/s"), "of the same time as the app's: {menu}");
}

/// They have no site.
#[test]
fn calls_and_games_have_one_line() {
    let data = [
        "used 1100000 0 268400000 268400000 /Applications/Web Browser.app",
        "at www.facebook.com 100000 0 60000000 60000000 /Applications/Web Browser.app",
        "at - 1000000 0 208400000 208400000 /Applications/Web Browser.app",
        "used 0 0 50000000 50000000 /Applications/FaceTime.app",
        "at - 0 0 50000000 50000000 /Applications/FaceTime.app",
        "used 0 0 5000 5000 /usr/bin/curl",
    ];
    let mac = FakeDesktop::new("calls", "allow * *\n", &data);
    let menu = mac.open("doorman://window/?menu");
    let words = texts(&menu).join("|");
    assert!(words.contains("|Web Browser|8.0 Mbit/s · Calls, games etc.|"), "{menu}");
    assert!(words.contains("|Calls, games etc.|208.4 MB · 8.0 Mbit/s|"), "{menu}");
    assert!(words.contains("|Calls, games etc.|50.0 MB|"), "{menu}");
    assert_eq!(words.matches("|Calls, games etc.|").count(), 2, "curl has none: {menu}");
    assert_eq!(words.matches("No connections lately.").count(), 1, "only curl has no line: {menu}");
    assert_eq!(
        menu.matches("<details class=\"place").count(),
        7,
        "all of each app, Facebook with its host, and the calls: {menu}"
    );

    let page = texts(&mac.open("doorman://window/?data")).join("|");
    let calls =
        "|www.facebook.com|60.0 MB|0.80 Mbit/s|Calls, games etc.|208.4 MB|8.0 Mbit/s|Change what Web Browser may do|";
    assert!(page.contains(calls), "all is there, so no others follow: {page}");
    assert!(page.contains("|FaceTime|50.0 MB|Calls, games etc.|50.0 MB|Change what FaceTime may do|"), "{page}");
    assert!(page.contains("|Others|5 KB|"), "{page}");
}

/// Its messages go on. Doorman can't slow calls down, and for every app, that would stop VPNs and the Mac's clock too.
#[test]
fn the_menu_can_block_only_the_calls_of_an_app() {
    let data = [
        "used 0 0 50000000 90000000 /Applications/WhatsApp.app",
        "at - 0 0 0 40000000 /Applications/WhatsApp.app", // the last call was earlier this month
    ];
    let mac = FakeDesktop::new("only-calls", "allow * *\n", &data);
    let label = "Calls, games etc. of WhatsApp";
    let row = |menu: &str| texts(&from(menu, label)).join("|");
    let menu = mac.open("doorman://window/?menu");
    assert!(
        row(&menu).starts_with("Calls, games etc.|Block it|Always|For an hour|Until it quits|Until restart|"),
        "{menu}"
    );
    assert!(!row(&menu).contains("For every app") && !row(&menu).contains("Speed"), "{menu}");
    let menu = mac.click(&from(&menu, label), "Always");
    assert_eq!(mac.current_rules(), "allow * *\nblock /Applications/WhatsApp.app calls\n");
    assert_eq!(mac.questions.borrow()[0], "block calls and games in WhatsApp");
    assert!(row(&menu).starts_with("Calls, games etc.|Blocked now|Allow it|Always|"), "{menu}");

    let page = mac.open("doorman://window/?profile=Default");
    assert!(texts(&page).contains(&"Calls, games etc.".into()), "{page}");
    assert_eq!((state(&page, "WhatsApp"), state(&page, label)), ("true", "false"));
    let page = mac.click(&page, label);
    assert_eq!((state(&page, "WhatsApp"), mac.current_rules().as_str()), ("true", "allow * *\n"));
}

/// Its line stands for all of them, whichever servers they use.
#[test]
fn the_dot_of_the_calls_blinks_while_an_app_tries_to_call() {
    let rules = "allow * *\nblock /Applications/WhatsApp.app calls\n";
    let mac = FakeDesktop::new("tries-to-call", rules, &["new block /Applications/WhatsApp.app calls"]);
    let menu = mac.open("doorman://window/?menu");
    let row = from(&menu, "Calls, games etc. of WhatsApp");
    assert!(row.split("</summary>").next().unwrap().contains("Trying to connect, but blocked"), "{menu}");
    let words = texts(&menu).join("|");
    assert_eq!(words.matches("Calls, games etc.").count(), 1, "{menu}");
    assert!(!words.contains("|calls|"), "{menu}");
}

/// A browser has many connections, and most sites have several hosts.
#[test]
fn the_menu_groups_the_connections_of_an_app_by_site() {
    let hosts = [
        "allow static.xx.fbcdn.net:443",
        "allow web.whatsapp.com:443",
        "block ads.example.com:443",
        "allow www.facebook.com:443",
        "allow 192.168.8.1:80",
        "allow 203.0.113.7:443",
        "allow cdn.example.com:443",
    ];
    let recent = hosts.map(|line| line.replacen(' ', " /Applications/Web Browser.app ", 1));
    let rules = "allow * *\nblock * ads.example.com\n";
    let mac = FakeDesktop::new("sites", rules, &recent.each_ref().map(String::as_str));
    let menu = mac.open("doorman://window/?menu");
    let groups: Vec<Vec<String>> = menu
        .split("<details class=\"site\"")
        .skip(1)
        .map(|group| {
            texts(&format!("<main{}", group.split("<div class=\"choices\"").collect::<Vec<_>>().join("<main")))
        })
        .collect();
    assert_eq!(groups.len(), 3, "{menu}");
    let has = |group: usize, words: &[&str]| words.iter().all(|word| groups[group].contains(&word.to_string()));
    assert!(has(0, &["Facebook", "static.xx.fbcdn.net", "www.facebook.com"]), "the latest comes first: {groups:?}");
    assert!(has(1, &["WhatsApp", "web.whatsapp.com"]) && has(2, &["example.com", "1 of 2 blocked", "cdn.example.com"]));
    assert!(menu.contains("icon?site=www.facebook.com") && menu.contains("aria-label=\"Facebook: 2 hosts\""));
    assert!(menu.contains("aria-label=\"WhatsApp: 1 host\""), "{menu}");

    let is_open = |host: &str| {
        let row = menu.split("<details").find(|row| row.contains(&format!("aria-label=\"{host}\""))).unwrap();
        row.split('>').next().unwrap().contains(" open")
    };
    assert!(is_open("web.whatsapp.com") && !is_open("www.facebook.com"), "the only one needs no click of its own");
    let addresses = menu.rsplit_once("<details class=\"site\"").unwrap().1;
    assert!(addresses.contains("192.168.8.1") && addresses.contains("203.0.113.7"), "they have no name: {menu}");
}

#[test]
fn the_dot_of_a_host_blinks_while_an_app_keeps_trying() {
    let app = "/Applications/Web Browser.app";
    let recent = [
        format!("allow {app} cdn.example.com:443"),
        format!("new block {app} ads.example.com:443"),
        format!("new allow {app} www.facebook.com:443"),
        format!("block {app} static.xx.fbcdn.net:443"),
        format!("new block {app} 203.0.113.7:443"),
    ];
    let rules = "allow * *\nblock * ads.example.com\nblock * static.xx.fbcdn.net\nblock * 203.0.113.7\n";
    let menu = FakeDesktop::new("trying", rules, &recent.each_ref().map(String::as_str)).open("doorman://window/?menu");
    let row =
        |label: &str| menu.split("<summary").find(|row| row.contains(&format!("aria-label=\"{label}\""))).unwrap();
    let blinks = |label: &str| {
        row(label).split("</summary>").next().unwrap().contains("aria-label=\"Trying to connect, but blocked\"")
    };
    for label in ["Connections of Web Browser", "example.com: 2 hosts", "ads.example.com", "203.0.113.7"] {
        assert!(blinks(label), "{label}: {}", row(label));
    }
    for label in ["cdn.example.com", "Facebook: 2 hosts", "www.facebook.com", "static.xx.fbcdn.net"] {
        assert!(!blinks(label), "{label}: {}", row(label));
    }
}

/// A permission without an end wouldn't hold off the next pause.
#[test]
fn the_menu_lets_a_large_download_through_for_a_while() {
    let rules = "allow * *\npause * * above 5 Mbit/s over 5 s for 1 h\nblock /usr/bin/curl a.example until 2026-12-22 17:00\nblock /usr/bin/curl b.example\n";
    let mac =
        FakeDesktop::new("paused", rules, &["block /usr/bin/curl a.example:443", "block /usr/bin/curl b.example:443"]);
    let menu = mac.open("doorman://window/?menu");
    let choices = |host: &str| {
        let place = menu
            .split("<details class=\"place\"")
            .find(|place| place.contains(&format!("aria-label=\"{host}\"")))
            .unwrap();
        texts(&format!("<main{}", place.split_once("class=\"choices\"").unwrap().1))
    };
    assert_eq!(
        choices("a.example")[..4],
        ["Allow this large download", "For an hour", "Until it quits", "Until restart"]
    );
    assert!(choices("b.example").contains(&"Always".to_string()));
}

/// Such as with a limit that someone has read off the connections.
#[test]
fn large_downloads_can_be_stopped() {
    let mut mac = FakeDesktop::new("pause", "allow * *\n", &DATA);
    let line = "2026-12-22 09:06:00|0|allow|/Applications/My Chat.app/Contents/MacOS/Chat|-|media.example.net|1.2.3.4:443|-|5|900000|-|-|1500000,900000,300000,150000|-|1";
    mac.log = vec![(1, line.replace('|', "\t").parse().unwrap())];
    let connections = mac.open("doorman://window/?connections&days=1&faster=5");
    let page = mac.click(&connections, "Pause large downloads of My Chat at media.example.net");
    assert!(mac.questions.borrow().is_empty(), "nothing has changed yet");
    let form = page.split_once("name=\"pause\"").unwrap().1.split_once("</form>").unwrap().0;
    for part in [
        "<option value=\"/Applications/My Chat.app\" selected>My Chat</option>",
        "value=\"media.example.net\"",
        "<option value=\"120\" selected>over 20 MB, such as long videos</option>",
        "<option value=\"30 min\" selected>",
        ">Google Chrome</option>",
    ] {
        assert!(form.contains(part), "{part} in {form}");
    }

    let save = "doorman://window/?profile=Default&pause";
    let page =
        mac.open(&format!("{save}&app=/Applications/My+Chat.app&to=https://media.example.net/&size=120&time=30+min"));
    let pause = "pause /Applications/My Chat.app *.media.example.net above 1.34 Mbit/s over 120 s for 30 min";
    assert_eq!(mac.current_rules(), format!("allow * *\n{pause}\n"));
    let question =
        "block *.media.example.net for 30 min whenever My Chat downloads more than 20.1 MB in 120 s from there";
    assert_eq!(mac.questions.borrow()[0], question);
    let words = texts(&page).join(" ");
    assert!(words.contains("My Chat *.media.example.net over 20 MB then blocked for 30 min"), "{words}");
    mac.click(&page, "Remove the pause for My Chat");
    assert_eq!(mac.current_rules(), "allow * *\n");

    let page = mac.open(&format!("{save}&app=*&to=youtube.com&size=600&time=2+h"));
    let whole_site = "pause * site:youtube.com above 1.34 Mbit/s over 600 s for 2 h\n";
    assert_eq!(mac.current_rules(), format!("allow * *\n{whole_site}"));
    assert!(texts(&page).contains(&"over 100 MB".into()), "{page}");
    fs::write(mac.folder.join("doorman.rules"), "allow * *\npause * * above 8 Mbit/s over 45 s for 2 h\n").unwrap();
    let page = texts(&mac.open("doorman://window/"));
    assert!(page.contains(&"over 45.0 MB in 45 s".into()), "someone has chosen that in Terminal: {page:?}");
    let wrong = |fields: &str, problem: &str| {
        let page = mac.open(&format!("{save}&app=*&time=2+h{fields}"));
        assert!(page.contains(problem), "{problem}: {page}");
    };
    wrong("&to=two+words&size=30", "“two words” isn’t a site such as example.com.");
    wrong("&to=a.com&size=7", "Choose a size.");
}

/// A limit can be for one app only. The command makes those.
#[test]
fn a_speed_limit_of_an_app_shows_too() {
    let mac = FakeDesktop::new("slow-app", "allow * *\nslow /Applications/Dropbox.app * to 2 Mbit/s\n", &[]);
    let page = mac.open("doorman://window/");
    assert!(texts(&page).contains(&"Dropbox".to_string()) && texts(&page).contains(&"2 Mbit/s".to_string()), "{page}");
    mac.click(&page, "Remove the limit for Dropbox");
    assert_eq!(mac.current_rules(), "allow * *\n");
}

/// Such as one profile for the phone's connection, and one for all the others.
#[test]
fn a_new_profile_is_for_one_internet_connection_or_for_any() {
    let mut mac = FakeDesktop::new("where", "allow * *\n", &[]);
    let any = "name=\"router\" value=\"\" checked";
    let form = mac.open("doorman://window/?new");
    assert!(form.contains(any) && texts(&form).contains(&"Any internet connection".into()), "{form}");
    assert_eq!(form.matches("name=\"router\"").count(), 1, "there is no other one: {form}");
    mac.open("doorman://window/?add=Everywhere&kind=block-list&router=&network=");
    assert!(!mac.rules("Everywhere").contains("use"));

    mac.routers = vec!["a4:91:b1:00:11:22".parse().unwrap()];
    let form = mac.open("doorman://window/?new");
    assert!(form.contains(any) && form.contains("name=\"router\" value=\"a4:91:b1:00:11:22\">"), "{form}");
    assert!(texts(&form).contains(&"This internet connection".into()) && form.contains("name=\"network\""), "{form}");
    mac.questions.take();
    let page = mac.open("doorman://window/?add=Travel&kind=allow-list&router=a4:91:b1:00:11:22&network=iPhone");
    assert!(page.contains("<h1>Travel</h1>") && texts(&page).contains(&"iPhone".into()), "{page}");
    assert!(mac.rules("Travel").ends_with("\nuse network a4:91:b1:00:11:22 iPhone\n"));
    let questions = mac.questions.take();
    assert!(questions.len() == 1 && questions[0].contains("“iPhone”"), "both with one approval: {questions:?}");
}

#[test]
fn a_new_profile_can_get_a_connection_from_another_one() {
    let mut mac = FakeDesktop::new("where-else", "allow * *\n", &[]);
    mac.open("doorman://window/?add=Work&kind=block-list");
    for (network, router) in [("Office", "a4:91:b1:00:11:22"), ("Home", "a4:91:b1:00:11:33")] {
        mac.open(&format!("doorman://window/?profile=Work&network={network}&router={router}"));
    }
    mac.routers = vec!["a4:91:b1:00:11:22".parse().unwrap()];
    let form = mac.open("doorman://window/?new");
    let words = texts(&form).join("|");
    let here = "|Office|This Mac is on this network now. Doorman switches to the profile at once, instead of Work.|";
    assert!(words.contains(&*for_this_system(here)) && !form.contains("name=\"network\""), "it has a name: {words}");
    assert!(words.contains("|Home|Doorman switches to the profile there, instead of Work.|"), "{words}");
    mac.open("doorman://window/?add=Travel&kind=allow-list&router=a4:91:b1:00:11:33");
    assert!(mac.rules("Travel").ends_with("\nuse network a4:91:b1:00:11:33 Home\n"));
    assert!(mac.rules("Work").contains("Office") && !mac.rules("Work").contains("Home"));
}

/// So nobody has to type it once more.
#[test]
fn what_someone_has_chosen_for_a_new_profile_stays_after_a_mistake() {
    let mut mac = FakeDesktop::new("after-a-mistake", "allow * *\n", &[]);
    mac.routers = vec!["a4:91:b1:00:11:22".parse().unwrap()];
    let form = mac.open("doorman://window/?add=Travel&kind=ask&router=a4:91:b1:00:11:22&network=+");
    assert!(form.contains("This internet connection needs a name, such as Home."), "{form}");
    assert!(form.contains("value=\"Travel\"") && form.contains("value=\"ask\" checked"), "{form}");
    assert!(form.contains("name=\"router\" value=\"a4:91:b1:00:11:22\" checked"), "{form}");
    assert!(mac.questions.take().is_empty() && link(&form, "Travel").is_none(), "nothing has changed: {form}");
    let form = mac.open("doorman://window/?add=Default&kind=ask&router=a4:91:b1:00:11:22&network=iPhone");
    assert!(form.contains("there already is a profile Default") && form.contains("value=\"iPhone\""), "{form}");
}

#[test]
fn a_profile_can_have_its_networks() {
    let mut mac = FakeDesktop::new("networks", "allow * *\n", &[]);
    mac.open("doorman://window/?add=Work&kind=block-list");
    let page = mac.open("doorman://window/?add=Travel&kind=allow-list");
    assert!(page.contains(&*for_this_system("This Mac isn’t on a network now.")), "{page}");
    mac.routers = vec!["a4:91:b1:00:11:22".parse().unwrap()];
    let form = "name=\"network\"";
    assert!(mac.open("doorman://window/?profile=Travel").contains(form));

    let page = mac.open("doorman://window/?profile=Travel&network=Hotel+Zur+Post&router=a4:91:b1:00:11:22");
    assert!(mac.rules("Travel").ends_with("\nuse network a4:91:b1:00:11:22 Hotel Zur Post\n"), "{page}");
    assert!(texts(&page).contains(&"Hotel Zur Post".to_string()) && !page.contains(form), "{page}");
    assert!(texts(&page).contains(&"This network".to_string()), "{page}");
    let work = mac.open("doorman://window/?profile=Work");
    assert!(
        work.contains("value=\"Hotel Zur Post\"") && texts(&work).contains(&"This network uses Travel.".into()),
        "{work}"
    );
    let nameless = mac.open("doorman://window/?profile=Work&network=+&router=a4:91:b1:00:11:22");
    assert!(nameless.contains("The network needs a name on a single line, such as Home."), "{nameless}");
    mac.open("doorman://window/?profile=Work&network=Hotel+Zur+Post&router=a4:91:b1:00:11:22");
    let question = mac.questions.borrow().last().unwrap().clone();
    assert!(question.ends_with(", and no longer the profile “Travel”"), "{question}");
    assert!(!mac.rules("Travel").contains("use"));
    mac.click(&mac.open("doorman://window/?profile=Work"), "Remove Hotel Zur Post");
    assert!(!mac.rules("Work").contains("use"));
}

/// What the firewall says about its lists.
fn about_lists(lines: &[String]) -> Vec<BlocklistStatus> {
    lines.iter().map(|line| line.replace(" | ", "\t").parse().unwrap()).collect()
}

/// One list for each purpose, from several addresses. People see whether somebody still looks after each of them.
#[test]
fn a_purpose_and_each_of_its_addresses_is_a_switch() {
    let mut mac = FakeDesktop::new("blocklists", "allow * *\n", &[]);
    let [first, second, other] = Purpose::Gambling.lists() else { panic!("the test is about three") };
    let page = mac.click(&mac.open("doorman://window/"), "Blocklists");
    assert_eq!((state(&page, "Gambling"), state(&page, first.name)), ("false", "false"));
    let page = mac.click(&page, "Gambling");
    let states = |page: &str| ["Gambling", first.name, second.name, other.name].map(|name| state(page, name) == "true");
    assert_eq!(states(&page), [true, true, true, false]);
    assert_eq!(mac.questions.borrow()[0], "block what is on the list “Gambling”");

    mac.blocklists = about_lists(&[
        "Gambling | 436601 | - | - | - | - | -".to_string(),
        format!("{} | 116547 | 2026-12-22 14:03:11 | 2026-12-22 | 1120 15 | - | -", first.address),
        format!("{} | 342623 | 2026-12-22 14:03:12 | 2026-07-20 | - | - | -", second.address),
    ]);
    let page = mac.open("doorman://window/?blocklists");
    let texts = texts(&page);
    for text in [
        "436,601 entries, without 22,569 duplicates",
        "2 of 3 lists",
        first.address,
        "116,547 entries",
        "Changed today: 1,120 added, 15 removed. Checked 14:03.",
        "342,623 entries",
        "No change since 20 July. Checked 14:03.",
    ] {
        assert!(texts.contains(&text.to_string()), "{text}: {page}");
    }
    assert_eq!(page.matches("class=\"old\"").count(), 1, "only the one from July: {page}");
    assert!(!page.contains("<details open"), "{page}");
    let page = mac.click(&page, second.name);
    assert_eq!(states(&page), [true, true, false, false]);
    let addresses = page.split_once("aria-label=\"Gambling\"").unwrap().1.split_once(first.name).unwrap().0;
    assert!(addresses.contains("<details open") && page.matches("<details open").count() == 1, "for the next click");
    let page = mac.click(&page, "Gambling");
    assert_eq!(states(&page), [false; 4]);
    let page = mac.click(&page, "Gambling");
    assert_eq!(states(&page), [true, true, false, false], "it remembers the choice");

    let page = mac.click(&mac.click(&page, other.name), "Reset the lists for Gambling");
    assert_eq!(states(&page), [true, true, true, false]);
    assert!(page.contains("<details open") && link(&page, "Reset the lists for Gambling").is_none(), "{page}");
    let page = mac.click(&mac.click(&page, first.name), second.name);
    assert!(link(&page, "Reset the lists for Gambling").is_none(), "it is off: {page}");
}

#[test]
fn a_click_looks_for_new_versions() {
    let mut mac = FakeDesktop::new("update-lists", "allow * *\n", &[]);
    let address = "https://example.com/ads.txt";
    let page = mac.open(&format!("doorman://window/?blocklists&add-list={address}"));
    let page = mac.click(&page, "Look for new versions now");
    assert!(mac.has_updated.get(), "{page}");
    mac.blocklists = about_lists(&[format!("{address} | 0 | - | - | - | waits | -")]);
    assert!(
        texts(&mac.open("doorman://window/?blocklists")).contains(&"Doorman is asking for the latest version.".into())
    );
    mac.blocklists = about_lists(&[format!("{address} | 0 | - | - | - | - | offline")]);
    let page = mac.open("doorman://window/?blocklists");
    assert!(texts(&page).contains(&"Couldn’t download it. offline".into()), "{page}");
}

#[test]
fn a_blocklist_can_come_from_anywhere() {
    let mac = FakeDesktop::new("own-list", "allow * *\n", &[]);
    let address = "https://example.com/ads.txt";
    let page = mac.open(&format!("doorman://window/?blocklists&add-list={address}"));
    assert_eq!(state(&page, address), "true");
    let page = mac.click(&page, address);
    assert_eq!(state(&page, address), "false", "it is off, but stays");
    let page = mac.open("doorman://window/?blocklists&add-list=http://example.com/ads.txt");
    let mistake = "“http://example.com/ads.txt” isn’t the address of a list. That starts with https://.";
    assert!(page.contains(mistake), "{page}");
}

#[test]
fn a_host_on_a_blocklist_is_off_until_a_rule_names_it() {
    let mut mac = FakeDesktop::new("listed", "allow * *\n", &["block /usr/bin/curl ads.com:443"]);
    mac.listed = "ads.com".into();
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "curl to ads.com"), "false");
    assert!(texts(&page).contains(&"on a blocklist".to_string()), "{page}");
    let page = mac.click(&page, "curl to ads.com");
    assert_eq!(
        (state(&page, "curl to ads.com"), mac.current_rules().as_str()),
        ("true", "allow * *\nallow /usr/bin/curl ads.com\n")
    );
    assert!(!page.contains("on a blocklist"), "{page}");
    let page = mac.click(&page, "curl to ads.com");
    assert_eq!((state(&page, "curl to ads.com"), mac.current_rules().as_str()), ("false", "allow * *\n"));
}

#[test]
fn a_program_on_a_blocklist_is_off_until_a_rule_names_it() {
    let mut mac = FakeDesktop::new("listed-program", "allow * *\n", &["block /usr/local/bin/updater ads.com:443"]);
    mac.listed = OwnList::from("/usr/local/bin/updater *").entries();
    let page = mac.open("doorman://window/");
    assert_eq!((state(&page, "updater"), state(&page, "updater to ads.com")), ("false", "false"));
    assert_eq!(texts(&page).iter().filter(|text| *text == "on a blocklist").count(), 2, "{page}");
    let page = mac.click(&page, "updater");
    assert_eq!((state(&page, "updater"), state(&page, "updater to ads.com")), ("true", "true"));
    assert_eq!(mac.current_rules(), "allow * *\nallow /usr/local/bin/updater *\n");
}

#[test]
fn the_log_says_which_blocklist_blocked_a_connection() {
    let mut mac = FakeDesktop::new("listed-log", "allow * *\n", &[]);
    let [hagezi, ..] = Purpose::Gambling.lists() else { panic!("it has several") };
    for (host, list) in [("a.example", "My ads"), ("b.example", hagezi.address), ("c.example", "-")] {
        let line = format!("2026-12-22 09:06:00|0|block|/usr/bin/curl|-|{host}|1.2.3.4:443|-|0|0|-|{list}");
        mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    }
    let page = mac.open("doorman://window/?connections");
    let words: Vec<String> = texts(&page).into_iter().filter(|text| text.starts_with("Blocked")).collect();
    assert_eq!(words.iter().filter(|text| *text == "Blocked").count(), 1, "{words:?}");
    for expected in ["Blocked by My ads".to_string(), format!("Blocked by Gambling ({})", hagezi.name)] {
        assert!(words.contains(&expected), "{words:?}");
    }
}

/// What an AI could answer.
const ANSWER: &str = "\
Block these:

```
# Name: My ads
ads.com                # ads
https://bank.example/track
*.telemetry.example    # reports about you
/usr/bin/curl *        # downloads
```
";

#[test]
fn the_answer_of_an_ai_becomes_a_list() {
    let mut mac = with_log("import");
    mac.clipboard = Some(ANSWER.to_string());
    let pages = mac.pages();
    let click = |page: &str, label: &str| open(&pages, &link(page, label).unwrap_or_else(|| panic!("{label}: {page}")));
    let preview = click(&open(&pages, "doorman://window/?blocklists"), "Import from the clipboard");
    let words = texts(&preview);
    for expected in ["ads.com", "ads", "*.telemetry.example", "reports about you", "/usr/bin/curl *"] {
        assert!(words.contains(&expected.to_string()), "{expected} in {words:?}");
    }
    let uses: Vec<&str> = words.iter().map(String::as_str).filter(|text| ["1", "2", "never"].contains(text)).collect();
    assert_eq!(uses, ["1", "never", "2"], "of the last 30 days: {preview}");
    assert!(words.contains(&"It covers 2 of the 4 connections of the last 30 days.".to_string()), "{words:?}");
    assert!(preview.contains("value=\"My ads\"") && preview.contains("Line 6"), "{preview}");
    assert!(words.iter().any(|text| text.contains("To block the whole site, write bank.example.")), "{words:?}");
    assert!(mac.questions.borrow().is_empty(), "nothing has changed yet");

    let page = open(&pages, "doorman://window/?blocklists&save=My+ads&line-5=on&line-7=on");
    assert_eq!(*mac.questions.borrow(), ["block the 2 entries of the list “My ads”: ads.com and *.telemetry.example"]);
    let file = mac.folder.join("doorman.lists/My ads.txt");
    let list = "# Name: My ads\nads.com                # ads\n*.telemetry.example    # reports about you\n";
    assert_eq!(fs::read_to_string(&file).unwrap(), list);
    assert_eq!(fs::read_to_string(mac.folder.join("doorman.blocklists")).unwrap(), "My ads\n");
    assert!(state(&page, "My ads") == "true" && texts(&page).contains(&"2 entries".to_string()), "{page}");

    let page = click(&page, "My ads");
    assert_eq!(state(&page, "My ads"), "false", "the switch leaves the list where it is");
    let list = click(&page, "Show My ads");
    assert!(texts(&list).contains(&"*.telemetry.example".to_string()), "{list}");
    open(&pages, "doorman://window/?blocklists&save=My+ads&line-2=on");
    assert_eq!(fs::read_to_string(&file).unwrap(), "# Name: My ads\nads.com                # ads\n");
    let again = open(&pages, "doorman://window/?blocklists&import=clipboard");
    assert!(again.contains("value=\"My ads 2\""), "the first one stays: {again}");
    let page = open(&pages, "doorman://window/?blocklists&save=My+ads&line-5=on");
    assert!(page.contains("There already is a list My ads.") && page.contains("*.telemetry.example"), "{page}");
    let page = click(&open(&pages, "doorman://window/?blocklists&list=My+ads"), "Delete this list");
    assert!(tag(&page, "My ads").is_none() && !file.exists(), "{page}");
    assert_eq!(fs::read_to_string(mac.folder.join("doorman.blocklists")).unwrap(), "");
}

/// Whatever is wrong with a list, nobody may be stuck with it.
#[test]
fn every_list_that_someone_added_can_be_deleted_from_the_page() {
    let mac = FakeDesktop::new("delete-lists", "allow * *\n", &[]);
    let (own, address) = (mac.folder.join("doorman.lists"), "https://example.com/my-list.txt");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("Damaged.txt"), b"\xff\xfe\0broken").unwrap();
    fs::write(mac.folder.join("doorman.blocklists"), format!("Damaged\n{address}\n")).unwrap();
    let page = mac.open("doorman://window/?blocklists");
    assert!(texts(&page).contains(&"its file is damaged".to_string()), "{page}");
    let page = mac.click(&page, address);
    assert_eq!(state(&page, address), "false", "the switch leaves it where it is: {page}");
    let page = mac.click(&page, address);
    assert_eq!(state(&page, address), "true");
    let page = mac.click(&page, &format!("Delete {address}"));
    assert!(!page.contains(address), "{page}");
    let page = mac.click(&page, "Delete Damaged");
    assert!(tag(&page, "Damaged").is_none() && fs::read_dir(&own).unwrap().count() == 0, "{page}");
    assert_eq!(mac.questions.borrow().last().unwrap(), "delete the list “Damaged”, so that it blocks nothing any more");
    assert!(!page.contains("aria-label=\"Delete "), "its own suggestions stay, but they are off");
}

#[test]
fn a_list_can_come_from_a_file() {
    let mut mac = FakeDesktop::new("import-file", "allow * *\n", &[]);
    let page = mac.open("doorman://window/?blocklists");
    assert!(mac.click(&page, "Import a file…").contains("<h1>Blocklists</h1>"), "nothing was picked");
    mac.file = Some("0.0.0.0 ads.example.com\n0.0.0.0 track.example.com\n".to_string());
    let page = mac.click(&page, "Import a file…");
    assert!(texts(&page).contains(&"0.0.0.0 track.example.com".to_string()), "{page}");
}

#[test]
fn says_when_the_clipboard_has_no_list() {
    let mut mac = with_log("import-nothing");
    let address = "doorman://window/?blocklists&import=clipboard";
    assert!(mac.open(address).contains("There is no block list on the clipboard."));
    mac.clipboard = Some("Sorry, I can't help with that.".to_string());
    assert!(mac.open(address).contains("There is no block list on the clipboard."));
    copy_for_ai(&mac, &mac.open("doorman://window/?connections"));
    mac.clipboard = Some(mac.copied.borrow().clone());
    let page = mac.open(address);
    assert!(page.contains("This is the question for the AI. Copy its answer instead."), "{page}");
}

/// For a chat that doesn't know it yet.
#[test]
fn the_format_can_be_copied() {
    let mac = FakeDesktop::new("format", "allow * *\n", &[]);
    let page = mac.click(&mac.open("doorman://window/?blocklists"), "Copy the format for an AI");
    assert!(
        mac.copied.borrow().contains(LIST_FORMAT.as_str()) && page.contains("Copied. Paste it into a chat"),
        "{page}"
    );
}

#[test]
fn an_ai_can_learn_the_commands() {
    let mac = FakeDesktop::new("terminal", "allow * *\n", &[]);
    let page = mac.click(&mac.open("doorman://window/"), "Terminal and AI");
    let commands =
        page.split("<code>").skip(1).map(|part| part.split_once("</code>").unwrap().0.replace("&quot;", "\""));
    let commands: Vec<String> = commands.collect();
    assert!(commands.len() == 5, "{page}");
    for command in commands {
        let words = command_line::split(command.strip_prefix("doorman ").unwrap()).unwrap();
        assert!(Options::parse(words).is_ok(), "{command}");
    }
    let page = mac.click(&page, "Copy the instructions");
    assert!(mac.copied.borrow().ends_with(HELP.as_str()) && page.contains("Copied."), "{page}");
}

#[test]
fn an_ai_can_explain_what_doorman_has_seen() {
    let mac = FakeDesktop::new("prompts", "allow * *\n", &[]);
    let page = mac.open("doorman://window/?terminal");
    for prompt in Prompt::ALL {
        let copied = mac.click(&page, &format!("Copy: {}", prompt.title));
        assert!(copied.contains("Copied. Paste it into a chat with an AI."), "{copied}");
        assert_eq!(*mac.copied.borrow(), prompt.text());
        let pages = mac.pages();
        let text = format!("output of prompt {} --with-data", prompt.name);
        let page = open(&pages, &link(&page, &format!("Copy with my data: {}", prompt.title)).unwrap());
        assert!(preview(&page) == text && *mac.copied.borrow() == prompt.text(), "people read it first: {page}");
        assert_eq!(link(&page, "Cancel").as_deref(), Some("?terminal"));
        let copied = open(&pages, &link(&page, "Copy").unwrap());
        assert!(copied.contains("Copied. Paste it into a chat with an AI."), "{copied}");
        assert_eq!(*mac.copied.borrow(), text);
    }
    mac.runs.set(false);
    let [first, ..] = Prompt::ALL;
    let page = mac.click(&page, &format!("Copy with my data: {}", first.title));
    assert!(page.contains("The firewall is off.") && !page.contains("Copied"), "{page}");
}

#[test]
fn an_export_can_leave_out_what_repeats() {
    let mut mac = FakeDesktop::new("repeats", "allow * *\nblock * *.ads.com\n", &[]);
    let helper = "/Applications/Chat.app/Contents/Helpers/Chat Helper.app/Contents/MacOS/Chat Helper";
    for (time, action, program, started_by, host, address) in [
        ("08:00", "allow", "/Applications/Chat.app/Contents/MacOS/Chat", "-", "a.chat.example.co.uk", "1.2.3.4:443"),
        ("08:01", "allow", helper, "/Applications/Chat.app/Contents/MacOS/Chat", "b.chat.example.co.uk", "1.2.3.5:80"),
        ("08:02", "allow", "/usr/bin/curl", "/bin/zsh", "other.co.uk", "1.2.3.6:443"),
        ("08:03", "allow", "/usr/bin/curl", "/bin/zsh", "x.ads.com", "1.2.3.7:443"),
        ("08:04", "allow", "/usr/bin/curl", "/bin/zsh", "-", "9.9.9.8:4000"),
        ("08:05", "allow", "/usr/bin/curl", "/bin/zsh", "-", "9.9.9.9:4000"),
        ("08:06", "allow", "/usr/bin/curl", "/tmp/run.sh (/bin/sh)", "-", "9.9.9.9:4000"),
        ("08:07", "block", "/usr/bin/curl", "/bin/zsh", "x.tracker.com", "1.2.3.7:443"),
    ] {
        let line = format!("2026-12-22 {time}:00|1|{action}|{program}|{started_by}|{host}|{address}|-|10|20");
        mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    }
    let all = mac.open("doorman://window/?connections");
    assert_eq!(rows(&all).len(), 8, "{all}");

    let combined = mac.click(&all, "One line for each app and site");
    let shown = rows(&combined);
    assert_eq!(shown.len(), 6, "{combined}");
    assert!(shown[5].contains("*.example.co.uk") && shown[5].contains("20 B") && shown[5].contains("40 B"));
    assert!(!shown[5].contains("started by"), "the app started its helper itself: {}", shown[5]);
    assert!(shown[2].contains("9.9.9.0/24:4000") && shown[1].contains("9.9.9.9:4000"), "only one address: {combined}");

    assert_eq!(choice(&combined, "Show"), "Everything");
    let allowed = mac.open("doorman://window/?connections&days=1&by=domain&only=allowed");
    assert_eq!(choice(&allowed, "Show"), "Only allowed");
    let blocked = rows(&mac.open("doorman://window/?connections&days=1&only=blocked")).join(" ");
    assert!(blocked.contains("Blocked") && !blocked.contains("Pause"), "{blocked}");
    assert!(rows(&allowed).len() == 4 && !allowed.contains("x.tracker.com"), "{allowed}");
    assert!(!allowed.contains("x.ads.com"), "a rule blocks it now: {allowed}");
    let new = mac.click(&allowed, "Hide what you exported before");
    assert_eq!(rows(&new).len(), 4, "there was no export yet");
    copy_for_ai(&mac, &new);
    let line = "\n/Applications/Chat.app,,,allow,,*.example.co.uk,1.2.3.5,Sri Lanka,80 443,";
    assert!(mac.copied.borrow().contains(line), "{}", mac.copied.borrow());

    let file = mac.folder.join("exported");
    assert!(!fs::read_to_string(&file).unwrap().contains("example"), "every program can read this file");
    let line = "2026-12-22 09:00:00|1|allow|/usr/bin/curl|/bin/zsh|new.example|1.2.3.8:443|-|10|20";
    mac.log.push((1, line.replace('|', "\t").parse().unwrap()));
    let new = mac.open("doorman://window/?connections&exported=no");
    let shown = rows(&new);
    let expected = ["new.example", "x.tracker.com", "x.ads.com"];
    assert!(shown.len() == 3 && shown.iter().zip(expected).all(|(row, host)| row.contains(host)), "{new}");
}

#[test]
fn the_connections_can_be_on_a_map() {
    let mac = with_log("map");
    let list = mac.click(&mac.open("doorman://window/?connections"), "7 days");
    assert!(texts(&list).contains(&"Sri Lanka".to_string()), "{list}");
    let map = mac.click(&list, "Map");
    let words = texts(&map);
    let expected = ["Sri Lanka", "Mail, Safari, curl", "3", "42 B"];
    assert!(words.windows(4).any(|part| part == expected), "{words:?}");
    let outlines = map.split_once("<figure").unwrap().1.matches("<path").count();
    assert_eq!(outlines, 236, "each country with an outline");

    let there = mac.click(&map, "Sri Lanka: 3 connections");
    assert_eq!((rows(&there).len(), rows(&list).len()), (3, 4), "without the local network");
    assert!(texts(&there).contains(&"Only connections to Sri Lanka.".to_string()), "{there}");
    assert_eq!(rows(&mac.click(&there, "Show all countries")).len(), 4);
}

#[test]
fn shows_how_often_each_rule_was_used() {
    let mut mac = with_log("statistics");
    let rules = "allow * *\nblock /usr/bin/curl *.ads.com\nblock /Applications/Old.app *\n";
    fs::write(mac.folder.join("doorman.rules"), rules).unwrap();
    mac.log.push((30, mac.log[1].1.clone()));
    let page = mac.click(&mac.open("doorman://window/"), "All rules");
    let rows = rows(&page);
    let expected = [
        ("Old", "every address", "never", "/Applications/Old.app"),
        ("curl", "*.ads.com", "2", "22 Dec"),
        ("Every app", "every address", "3", "22 Dec"),
    ];
    assert_eq!(rows.len(), expected.len());
    for (row, (app, to, count, last)) in rows.iter().zip(expected) {
        assert!([app, to, count, last].iter().all(|part| row.contains(part)), "{app} {to} {count} {last} in {row}");
    }
    let page = mac.click(&page, "Remove block /Applications/Old.app *");
    assert_eq!(mac.current_rules(), "allow * *\nblock /usr/bin/curl *.ads.com\n");
    assert!(page.contains("<h1>Rules of Default</h1>"), "it stays on this page: {page}");
}

#[test]
fn an_app_can_be_switched_for_an_hour() {
    let rules = "allow * *\nblock /Applications/Dropbox.app *\n";
    let mac = FakeDesktop::new("hour", rules, &["allow /usr/bin/curl example.com:443"]);
    let page = mac.click(&mac.open("doorman://window/"), "Block curl for an hour");
    assert_eq!(mac.current_rules(), format!("{rules}block /usr/bin/curl * until 2026-12-22 17:00\n"));
    assert!(state(&page, "curl") == "false" && texts(&page).contains(&"until 17:00".to_string()), "{page}");
    let page = mac.click(&page, "Allow Dropbox for an hour");
    let page = mac.click(&mac.click(&page, "curl"), "All rules");
    let expected =
        "allow * *\nblock /Applications/Dropbox.app *\nallow /Applications/Dropbox.app * until 2026-12-22 17:00\n";
    assert_eq!(mac.current_rules(), expected);
    mac.click(&page, "Remove allow /Applications/Dropbox.app * until 2026-12-22 17:00");
    assert_eq!(mac.current_rules(), rules);
}

#[test]
fn says_what_went_wrong() {
    let mut mac = FakeDesktop::new("errors", "allow * *\n", &[]);
    mac.open("doorman://window/?add=Travel&kind=ask");
    assert!(mac.open("doorman://window/?add=Travel&kind=ask").contains("there already is a profile Travel"));
    assert!(mac.open("doorman://window/?add=a%2Fb&kind=ask").contains("can’t be the name of a profile"));
    assert!(!mac.open("doorman://window/").contains("Doorman is off"));
    mac.activity = None;
    assert!(mac.open("doorman://window/").contains("Doorman isn’t running"));
    fs::write(mac.folder.join("doorman.profiles/Default.rules"), "alow * *\n").unwrap();
    assert!(mac.open("doorman://window/").contains("line 1"));
}

/// Apps choose their own paths.
#[test]
fn an_app_cannot_put_anything_else_on_the_page() {
    let mac = FakeDesktop::new("escape", "allow * *\n", &["allow /tmp/<script>\"&'.app example.com:443"]);
    let page = mac.open("doorman://window/");
    assert_eq!(page.matches("<script").count(), 1, "{page}"); // Doorman's own
    let page = mac.click(&page, "&lt;script&gt;&quot;&amp;'");
    assert_eq!(mac.current_rules(), "allow * *\nblock /tmp/<script>\"&'.app *\n");
    assert_eq!(state(&page, "&lt;script&gt;&quot;&amp;'"), "false");
}

#[test]
fn the_menu_switches_apps_and_connections_at_once() {
    let recent = [DATA[1], DATA[0], "allow /usr/bin/curl example.com:443", "allow /usr/bin/curl example.com:80"];
    let mac = FakeDesktop::new("menu", "allow * *\n", &recent);
    let menu = mac.open("doorman://window/?menu");
    let words = texts(&menu);
    let chrome = words.iter().position(|text| text == "Google Chrome").unwrap();
    assert!(chrome < words.iter().position(|text| text == "curl").unwrap(), "it has used the most: {words:?}");
    assert!(
        menu.contains("8.8 Mbit/s</span> · 210.3 MB today")
            && menu.contains("icon?app=%2FApplications%2FGoogle+Chrome.app"),
        "{menu}"
    );
    assert_eq!(
        words.iter().filter(|text| *text == "example.com").count(),
        2,
        "the site and its host, whatever the port"
    );
    let menu = mac.click(&menu, "curl");
    assert_eq!((state(&menu, "curl"), mac.current_rules().as_str()), ("false", "allow * *\nblock /usr/bin/curl *\n"));
    let menu = mac.click(&menu, "curl");
    assert_eq!(mac.current_rules(), "allow * *\n");
    let host = |menu: &str| from(&from(menu, "All connections of curl"), "example.com");
    mac.click(&host(&menu), "1.1");
    let menu = mac.click(&host(&menu), "For an hour");
    let rules = "allow * *\nslow /usr/bin/curl example.com to 1.1 Mbit/s\nblock /usr/bin/curl example.com until 2026-12-22 17:00\n";
    assert_eq!(mac.current_rules(), rules);
    assert!(texts(&menu).contains(&"blocked until 17:00".to_string()), "{menu}");
    let last = "block curl (/usr/bin/curl) at example.com until 17:00";
    assert_eq!((mac.questions.borrow().len(), mac.questions.borrow()[3].as_str()), (4, last), "one for each click");
}

/// Whatever belongs to it shares the speed.
#[test]
fn a_whole_app_or_site_can_be_slower() {
    let recent = ["allow /usr/bin/curl www.example.com:443", "allow /usr/bin/curl cdn.example.com:443"];
    let mac = FakeDesktop::new("whole", "allow * *\n", &recent);
    let whole_app = |menu: &str| from(menu, "All connections of curl");
    let whole_site = |menu: &str| from(menu, "All of example.com");
    let menu = mac.open("doorman://window/?menu");
    let menu = mac.click(&whole_app(&menu), "2.5");
    assert_eq!(mac.current_rules(), "allow * *\nslow /usr/bin/curl * to 2.5 Mbit/s\n");
    assert!(texts(&whole_app(&menu)).contains(&"at most 2.5 Mbit/s".to_string()), "{menu}");
    mac.click(&whole_site(&menu), "1.1");
    let rules = "allow * *\nslow /usr/bin/curl * to 2.5 Mbit/s\nslow /usr/bin/curl site:example.com to 1.1 Mbit/s\n";
    assert_eq!(mac.current_rules(), rules);
    let menu = mac.click(&whole_site(&mac.open("doorman://window/?menu")), "For an hour");
    assert!(mac.current_rules().ends_with("\nblock /usr/bin/curl site:example.com until 2026-12-22 17:00\n"), "{menu}");

    fs::write(mac.folder.join("doorman.rules"), "allow * *\n").unwrap();
    let page = mac.open("doorman://window/");
    assert!(page.contains("aria-label=\"App to slow down\"") && page.contains("<option value=\"/usr/bin/curl\">curl"));
    let page = mac.open("doorman://window/?profile=Default&slow=&app=%2Fusr%2Fbin%2Fcurl&speed=3");
    assert_eq!(mac.current_rules(), "allow * *\nslow /usr/bin/curl * to 3 Mbit/s\n");
    assert_eq!(mac.questions.borrow().last().unwrap(), "slow down curl (/usr/bin/curl) everywhere to 3 Mbit/s");
    assert!(texts(&page).windows(2).any(|pair| pair == ["curl", "all connections"]), "{page}");
    mac.click(&page, "Remove the limit for curl");
    assert_eq!(mac.current_rules(), "allow * *\n");
    assert!(mac.open("doorman://window/?profile=Default&slow=&app=&speed=3").contains("Choose an app."));
}

/// Someone chooses the apps. Whatever a program has changed is there to be taken back.
#[test]
fn people_choose_what_an_ai_may_restrict() {
    let mut mac = FakeDesktop::new("ai-scope", "allow * *\n", &DATA);
    let rules = mac.folder.join("doorman.rules");
    let page = mac.click(&mac.open("doorman://window/"), "Terminal and AI");
    let chrome = "An AI may restrict Google Chrome";
    assert_eq!(state(&page, chrome), "false");
    assert!(!page.contains("Take all back") && tag(&page, "An AI may restrict Software Update").is_none(), "{page}");
    let page = mac.click(&page, chrome);
    assert_eq!(state(&page, chrome), "true");
    assert!(page.contains("<details class=\"section\" open"), "one can choose others too: {page}");
    let purpose = "let every program, and so an AI, block or slow down Google Chrome without asking you";
    assert_eq!(mac.questions.borrow()[0], purpose);
    mac.choice = Some("/Applications/WhatsApp.app".parse().unwrap());
    let page = mac.click(&page, "Another app…");
    assert_eq!(state(&page, "An AI may restrict WhatsApp"), "true");
    let page = mac.click(&page, "An AI may restrict WhatsApp");
    assert!(tag(&page, "An AI may restrict WhatsApp").is_none(), "it hasn't used any data: {page}");

    let make = |words: &str| {
        let options = Options::parse(command_line::split(words).unwrap()).unwrap();
        AiChanges::new(&rules).make(options.step, "/opt/claude", "2026-12-22 14:01:00".parse().unwrap()).unwrap()
    };
    make("block '/Applications/Google Chrome.app' ads.example.com");
    make("slow '/Applications/Google Chrome.app' example.com to 1.1 Mbit/s");
    make("block '/Applications/Google Chrome.app' example.org");
    let page = mac.open("doorman://window/?terminal");
    for text in ["Google Chrome is blocked at ads.example.com", "By claude, 14:01, in the profile Default"] {
        assert!(texts(&page).contains(&text.to_string()), "{text}: {page}");
    }
    let asked = mac.questions.borrow().len();
    let page = mac.click(&page, "Take back: Google Chrome is blocked at ads.example.com");
    assert!(!mac.current_rules().contains("ads.example.com") && mac.current_rules().lines().count() == 3);
    let page = mac.click(&page, "Take all back");
    assert_eq!((mac.current_rules().as_str(), page.contains("Take all back")), ("allow * *\n", false));
    assert_eq!(mac.questions.borrow().len(), asked, "that needs no password");
}
