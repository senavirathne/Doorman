//! The simple mode, and the switch between it and the advanced one. The tests click links and choose from lists, and the
//! real command does the work.

mod fake_desktop;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use doorman::{
    AiApps, AiChanges, Blocklist, Kind, ListsInUse, Options, Pages, Period, Profiles, Purpose, VERSION, command_line,
    for_this_system,
};

use fake_desktop::{FakeDesktop, choice, link, open, state, tag, texts};

const EDGE: &str = "/Applications/Microsoft Edge.app";
const DATA: [&str; 7] = [
    "used 0 1000 12000000 90000000 /System/Library/CoreServices/Software Update.app",
    "used 0 3000000 84000000 84000000 /Applications/Dropbox.app",
    "used 1100000 5000000 268400000 1254000000 /Applications/Microsoft Edge.app",
    "allow /Applications/Microsoft Edge.app www.facebook.com:443",
    "allow /Applications/Microsoft Edge.app static.xx.fbcdn.net:443",
    "allow /Applications/Microsoft Edge.app web.whatsapp.com:443",
    "allow /Applications/Microsoft Edge.app 203.0.113.7:443",
];

fn mac(name: &str, rules: &str) -> FakeDesktop {
    FakeDesktop::simple(&format!("simple-{name}"), rules, &DATA)
}

#[test]
fn doorman_is_simple_at_first() {
    let mac = mac("first", "allow * *\n");
    for page in [mac.open("doorman://window/"), mac.open("doorman://window/?menu")] {
        assert_eq!((state(&page, "Simple"), state(&page, "Advanced")), ("true", "false"));
        let texts = texts(&page);
        assert!(texts.contains(&"364.4 MB".into()) && texts.contains(&"268.4 MB".into()), "{page}");
        assert!(page.find("Microsoft Edge").unwrap() < page.find("Dropbox").unwrap(), "who used the most comes first");
        assert!(!page.contains("<nav") && texts.iter().filter(|text| text.contains("bit/s")).count() == 1, "{page}");
        assert!(
            tag(&page, "Software Update").is_none() && texts.contains(&"12.0 MB".into()),
            "a part of macOS: {page}"
        );
    }
}

#[test]
fn the_simple_mode_also_says_which_version_this_is() {
    let mac = mac("about", "allow * *\n");
    let page = mac.click(&mac.open("doorman://window/"), "About Doorman");
    assert!(texts(&page).join("|").contains(&format!("|Version|{VERSION}|")), "{page}");
    assert!(!page.contains("<nav") && link(&page, "Done").as_deref() == Some("?"), "{page}");
    assert!(page.contains("aria-checked=\"true\" href=\"?mode=simple\""), "it can change the mode: {page}");
    let page = mac.click(&page, "Report a problem");
    assert!(page.contains("<textarea") && !page.contains("<nav"), "{page}");
    assert_eq!(link(&page, "Done").as_deref(), Some("?"));
}

#[test]
fn the_simple_mode_has_the_schedule_too() {
    let mac = mac("schedule", "allow * *\n");
    let page = mac.click(&mac.open("doorman://window/"), "Schedule…");
    assert!(page.contains("There are no times yet.") && !page.contains("<nav"), "{page}");
    Profiles::new(mac.folder.join("doorman.rules")).add(&"Work".parse().unwrap(), Kind::AllowList).unwrap();
    let page = mac.open("doorman://window/?schedule&profile=Work&tue=on&from=09:00&to=17:00");
    assert!(texts(&page).contains(&"Tuesday, 09:00 to 17:00".into()) && !page.contains("<nav"), "{page}");
    assert_eq!(link(&page, "Done").as_deref(), Some("?"));
    mac.open("doorman://window/?use=Work");
    let page = mac.open("doorman://window/");
    assert_eq!(link(&page, "until 17:00").as_deref(), Some("?schedule"), "{page}");
    assert_eq!(link(&mac.open("doorman://window/?menu"), "until 17:00").as_deref(), Some("open?schedule"));
}

#[test]
fn the_simple_mode_has_the_settings_too() {
    let mac = mac("settings", "allow * *\n");
    let page = mac.click(&mac.open("doorman://window/"), "Settings");
    assert!(page.contains("<h1>Settings</h1>") && !page.contains("<nav"), "{page}");
    let page = mac.click(&page, "Dark");
    assert_eq!((state(&page, "Dark"), state(&page, "Simple")), ("true", "true"), "{page}");
    assert_eq!(link(&page, "Done").as_deref(), Some("?"));
}

#[test]
fn every_page_can_change_the_mode() {
    let mac = mac("mode", "allow * *\n");
    let settings = || fs::read_to_string(mac.folder.join("settings")).unwrap();
    let page = mac.click(&mac.open("doorman://window/"), "Advanced");
    assert!(page.contains("<nav") && settings().contains("\nmode advanced\n"), "{page}");
    let pages =
        ["", "?data", "?connections", "?blocklists", "?terminal", "?settings", "?new", "?profile=Default&rules"];
    for address in pages.into_iter().chain(["?menu", "?profile=Nobody&kind=ask", "?blocklists&import=clipboard"]) {
        let page = mac.open(&format!("doorman://window/{address}"));
        assert_eq!((state(&page, "Simple"), state(&page, "Advanced")), ("false", "true"), "{address}");
    }
    let answer = mac.pages().open("doorman://window/mode");
    assert_eq!((answer.content_type, answer.body.as_str()), ("text/plain", "advanced"), "an open window asks for it");
    let menu = mac.click(&mac.open("doorman://window/?menu"), "Simple");
    assert!(settings().contains("\nmode simple\n") && state(&menu, "Simple") == "true", "{menu}");
    assert!(!mac.open("doorman://window/?connections").contains("<nav"), "the window follows");
}

/// At a glance: whether it does something, what new apps may do, and what comes next.
#[test]
fn the_window_says_what_doorman_does() {
    let mac = mac("state", "allow * *\n");
    let state = || {
        let page = mac.open("doorman://window/");
        let (_, state) = page.split_once("<p class=\"state\">").unwrap_or(("", ""));
        state.split_once("</p>").map(|(state, _)| state.to_string()).unwrap_or_default()
    };
    assert_eq!(state(), "Doorman is on. New apps can connect.");
    let profiles = Profiles::new(mac.folder.join("doorman.rules"));
    let [default, work, ask] = ["Default", "Work", "New"].map(|name| name.parse().unwrap());
    profiles.add(&work, Kind::AllowList).unwrap();
    profiles.add(&ask, Kind::Ask).unwrap();
    mac.open("doorman://window/?schedule&profile=Work&wed=on&from=09:00&to=17:00");
    assert_eq!(state(), "Doorman is on. New apps can connect. Next: Work, tomorrow 09:00.");
    profiles.switch_to(&work).unwrap();
    assert_eq!(state(), "Doorman is on. New apps can’t connect. Next: Work, tomorrow 09:00.");
    profiles.switch_to(&ask).unwrap();
    assert!(state().starts_with("Doorman is on. It asks you about new apps."), "{}", state());
    profiles.switch_to(&default).unwrap();
    mac.open("doorman://window/?schedule&profile=Work&tue=on&from=09:00&to=17:00");
    let chosen = "It is time for Work, but someone has chosen Default. That stays until 17:00.";
    assert_eq!(state(), format!("Doorman is on. New apps can connect. {chosen}"));
}

#[test]
fn the_simple_mode_says_until_when_doorman_is_off() {
    let mac = mac("off-until", "allow * *\n");
    mac.open("doorman://window/?use=");
    for address in ["doorman://window/", "doorman://window/?menu"] {
        assert!(
            mac.open(address).contains("Doorman is off, so every app can connect. Choose a profile to turn it on.")
        );
    }
    mac.open("doorman://window/?schedule&profile=Off&tue=on&from=09:00&to=17:00");
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.open(address);
        assert!(page.contains("Doorman is off until 17:00, so every app can connect."), "{page}");
    }
}

/// Someone approves it with a fingerprint or the password, as in the menu.
#[test]
fn a_switch_blocks_an_app() {
    let mac = mac("app", "allow * *\n");
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.click(&mac.open(address), "Dropbox");
        assert_eq!(state(&page, "Dropbox"), "false");
        assert_eq!(mac.current_rules(), "allow * *\nblock /Applications/Dropbox.app *\n");
        let page = mac.click(&page, "Dropbox");
        assert_eq!((state(&page, "Dropbox"), mac.current_rules().as_str()), ("true", "allow * *\n"));
        assert_eq!(mac.questions.take(), ["block Dropbox everywhere", "remove the rule for Dropbox everywhere"]);
    }
    mac.cancels.set(true);
    let page = mac.click(&mac.open("doorman://window/"), "Dropbox");
    assert!(state(&page, "Dropbox") == "true" && !page.contains("role=\"alert\""), "nothing has changed: {page}");
}

/// What the page shows and says about the last click.
fn answer(page: &str) -> (String, String) {
    let notes: Vec<&str> = page.split(" class=\"answer").skip(1).collect();
    assert!(notes.len() < 2, "it says so only once: {page}");
    let Some(note) = notes.first() else { return Default::default() };
    let (attributes, rest) = note.split_once('>').unwrap();
    let said = attributes.split_once("data-said=\"").unwrap().1.split_once('"').unwrap().0;
    (rest.split_once('<').unwrap().0.to_string(), said.to_string())
}

/// Otherwise nobody knows whether something has changed, or whether Doorman has noticed the click at all.
#[test]
fn the_answer_to_a_click_stands_next_to_it() {
    let call = "at - 0 0 60000000 60000000 /Applications/Dropbox.app";
    let mac = FakeDesktop::simple("simple-answer", "allow * *\n", &[&DATA[..], &[call]].concat());
    Profiles::new(mac.folder.join("doorman.rules")).add(&"Work".parse().unwrap(), Kind::AllowList).unwrap();
    let app = "app=%2FApplications%2FDropbox.app";
    let edge = "app=%2FApplications%2FMicrosoft+Edge.app";
    for (click, before, after, name, verb) in [
        (format!("{app}&set=block"), "allowed", "blocked", "Dropbox", "is"),
        (format!("{app}&to=calls&set=allow"), "blocked", "allowed", "Calls, games etc. of Dropbox", "are"),
        (format!("{edge}&site=www.facebook.com&set=block"), "allowed", "blocked", "Facebook in Microsoft Edge", "is"),
        ("quality=1.1+Mbit/s".into(), "in full quality", "at most 1.1 Mbit/s", "Videos", "are"),
        ("ads=on".into(), "allowed", "blocked", "Ads and trackers", "are"),
        ("amount=2+GB&time=a+day".into(), "unlimited", "limited to 2 GB each day", "Data use", "is"),
        ("use=Work".into(), "in use", "in use", "Work", "is"),
    ] {
        let address = format!("doorman://window/?{click}");
        mac.cancels.set(true);
        let name_before = if name == "Work" { "Default" } else { name };
        let cancelled =
            (format!("Cancelled · still {before}"), format!("Cancelled. {name_before} {verb} still {before}."));
        assert_eq!(answer(&mac.open(&address)), cancelled, "{click}");
        mac.cancels.set(false);
        let (first, rest) = after.split_at(1);
        let done = (format!("{}{rest} now", first.to_uppercase()), format!("{name} {verb} {after} now."));
        assert_eq!(answer(&mac.open(&address)), done, "{click}");
    }
    assert_eq!(answer(&mac.open("doorman://window/")), Default::default(), "nobody has clicked");
}

/// Each page only speaks of what someone has clicked there.
#[test]
fn an_answer_doesnt_come_up_on_another_page() {
    let mac = mac("answer-once", "allow * *\n");
    let pages = mac.pages();
    let cancelled = "Cancelled. Nothing has changed.";
    mac.cancels.set(true);
    open(&pages, "doorman://window/?app=%2FApplications%2FDropbox.app&set=block");
    assert!(!open(&pages, "doorman://window/?settings").contains(cancelled));
    let schedule = open(&pages, "doorman://window/?schedule&profile=Off&mon=on&from=09:00&to=17:00");
    assert!(schedule.contains(cancelled), "{schedule}");
    assert!(!open(&pages, "doorman://window/?").contains(cancelled));
}

/// It has other rows, with single hosts.
#[test]
fn the_advanced_menu_answers_too() {
    let mac = mac("answer-menu", "allow * *\n");
    fs::write(mac.folder.join("settings"), "mode advanced\n").unwrap();
    let menu = "doorman://window/?menu";
    let dropbox = format!("{menu}&app=%2FApplications%2FDropbox.app&set=block");
    let host = format!("{menu}&rule={}", format!("block {EDGE} www.facebook.com").replace(' ', "+"));
    mac.cancels.set(true);
    assert_eq!(answer(&mac.open(&dropbox)).1, "Cancelled. Dropbox is still allowed.");
    assert_eq!(answer(&mac.open(&host)).0, "Cancelled · still allowed");
    mac.cancels.set(false);
    assert_eq!(answer(&mac.open(&host)).1, "www.facebook.com in Microsoft Edge is blocked now.");
    assert_eq!(answer(&mac.open(&dropbox)).0, "Blocked now");
}

/// The page loads again each second meanwhile. It shows what applies until someone approves the change, and another click
/// doesn't make macOS ask twice.
#[test]
fn a_page_says_that_macos_asks() {
    let mac: &'static FakeDesktop = Box::leak(Box::new(mac("waiting", "allow * *\n")));
    let pages: &'static Pages<&FakeDesktop> = Box::leak(Box::new(mac.pages()));
    let is_asking = move || pages.open("doorman://window/asking").body;
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let block = "doorman://window/?app=%2FApplications%2FDropbox.app&set=block";
    let sees = Rc::clone(&seen);
    *mac.while_asking.borrow_mut() = Some(Box::new(move || {
        sees.borrow_mut().extend(["doorman://window/?", block].map(|address| open(pages, address)));
        assert_eq!(is_asking(), "yes");
    }));
    let page = open(pages, block);
    assert_eq!((mac.questions.borrow().len(), seen.borrow().len()), (1, 2));
    for page in &*seen.borrow() {
        assert_eq!(
            (state(page, "Dropbox"), answer(page).0.as_str()),
            ("true", &*for_this_system("Waiting for macOS approval…"))
        );
    }
    let first = for_this_system("Answer the question that macOS shows first.");
    assert!(seen.borrow()[1].contains(&*first), "the other click has no effect");
    assert_eq!(
        (state(&page, "Dropbox"), answer(&page).0.as_str(), is_asking().as_str()),
        ("false", "Blocked now", "no")
    );
    assert_eq!(answer(&open(pages, "doorman://window/?")).0, "Blocked now", "it stays when the page loads again");
    fs::remove_dir_all(&mac.folder).unwrap();
}

/// The app does what the pin says, and the page only shows it.
#[test]
fn the_menu_can_be_pinned() {
    let mac = mac("pin", "allow * *\n");
    for mode in ["simple", "advanced"] {
        fs::write(mac.folder.join("settings"), format!("mode {mode}\n")).unwrap();
        let menu = mac.open("doorman://window/?menu");
        assert_eq!(link(&menu, "Pin").as_deref(), Some("pin"), "{menu}");
        assert!(tag(&menu, "Pin").unwrap().contains("aria-pressed=\"false\""));
        let (main, pin) = (menu.find("</main>").unwrap(), menu.find("aria-label=\"Pin\"").unwrap());
        assert!(main < pin, "it stays as it is when the numbers count on");
        assert_eq!(link(&mac.open("doorman://window/"), "Pin"), None, "the window is one already");
    }
}

/// Whoever opens an app to look at its sites can't change anything by that. With the keyboard and VoiceOver, these are two
/// controls.
#[test]
fn a_switch_is_apart_from_what_opens_an_app() {
    let mac = mac("apart", "allow * *\n");
    for mode in ["simple", "advanced"] {
        fs::write(mac.folder.join("settings"), format!("mode {mode}\n")).unwrap();
        let page = mac.open("doorman://window/?menu");
        let openers: Vec<&str> =
            page.split("<summary").skip(1).map(|part| part.split_once("</summary>").unwrap().0).collect();
        assert!(openers.iter().any(|opener| opener.contains("of Dropbox\"")), "{page}");
        assert!(!openers.iter().any(|opener| opener.contains("<a ") || opener.contains("<select")), "{page}");
        let (switch, opener) = (page.find("aria-label=\"Dropbox\"").unwrap(), page.find("of Dropbox\"").unwrap());
        assert!(switch < opener, "with the keyboard, the switch comes first, and then the sites: {page}");
    }
}

/// The rows, by the label or the name that they begin with, where a red dot blinks.
fn blinking<'a>(page: &'a str, rows: &str, names: &[&'a str]) -> Vec<&'a str> {
    let rows = page.split(rows).skip(1).filter(|row| row.contains("aria-label=\"Trying to connect, but blocked\""));
    rows.filter_map(|row| names.iter().find(|name| row.contains(**name)).copied()).collect()
}

#[test]
fn a_red_dot_blinks_while_an_app_keeps_trying() {
    let mut mac = mac("trying", "allow * *\nblock * www.facebook.com\nblock /Applications/Dropbox.app *\n");
    let open = |mac: &FakeDesktop| [mac.open("doorman://window/"), mac.open("doorman://window/?menu")];
    for page in open(&mac) {
        assert!(!page.contains("Trying to connect, but blocked"), "that was some time ago: {page}");
    }
    let new = [
        "new block /Applications/Microsoft Edge.app www.facebook.com:443",
        "new allow /Applications/Dropbox.app www.dropbox.com:443",
    ];
    mac.activity = Some([&DATA[..], &new].concat().join("\n").parse().unwrap());
    for page in open(&mac) {
        let apps = ["Sites of Microsoft Edge", "Sites of Dropbox"];
        assert_eq!(blinking(&page, "<div class=\"entry\"", &apps), ["Sites of Microsoft Edge"], "{page}");
        let sites = [">Facebook<", ">WhatsApp<"];
        assert_eq!(blinking(&page, "<li", &sites), [">Facebook<"], "{page}");
        assert!(!page.contains(">Trying") && !page.contains("title=\"Trying"), "the dot has no text: {page}");
    }
}

#[test]
fn an_app_that_is_off_stays_on_the_list() {
    let mac = mac("off", "allow * *\nblock /Applications/Chess.app *\nblock /Applications/Mail.app example.com\n");
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "Chess"), "false");
    assert!(tag(&page, "Mail").is_none(), "that one may connect: {page}");
    assert_eq!(state(&mac.click(&page, "Chess"), "Dropbox"), "true");
    assert_eq!(mac.current_rules(), "allow * *\nblock /Applications/Mail.app example.com\n");
}

/// Also what someone has blocked long ago, or an AI. Without a try in the log, there is nothing to explain.
#[test]
fn a_site_that_a_rule_blocks_has_an_explanation() {
    let rules = format!("allow * *\nblock {EDGE} site:facebook.com\nblock {EDGE} site:web.whatsapp.com\n");
    let tried = "block /Applications/Microsoft Edge.app www.facebook.com:443";
    let mac = FakeDesktop::simple("simple-ruled", &rules, &[&DATA[..], &[tried]].concat());
    let page = mac.open("doorman://window/");
    let why = "?why&app=%2FApplications%2FMicrosoft+Edge.app&to=www.facebook.com";
    assert_eq!(link(&page, "Why is Facebook blocked?"), Some(format!("{why}&back=%3F")));
    assert_eq!(link(&page, "Why is WhatsApp blocked?"), None);
    assert_eq!(link(&mac.open("doorman://window/?menu"), "Why is Facebook blocked?"), Some(format!("open{why}")));
}

#[test]
fn a_site_of_an_app_has_a_switch() {
    let mac = mac("site", "allow * *\n");
    let page = mac.open("doorman://window/");
    assert!(page.contains("icon?site=www.facebook.com") && !page.contains("fbcdn.net"), "{page}");
    assert!(texts(&page).contains(&"And 1 address without a name".into()), "{page}");
    let page = mac.click(&page, "Microsoft Edge to Facebook");
    let sites =
        |page: &str| ["Facebook", "WhatsApp"].map(|site| state(page, &format!("Microsoft Edge to {site}")).to_string());
    assert_eq!((state(&page, "Microsoft Edge"), sites(&page)), ("true", ["false", "true"].map(String::from)));
    assert_eq!(mac.current_rules(), format!("allow * *\nblock {EDGE} site:facebook.com\n"));
    let page = mac.click(&page, "Microsoft Edge to Facebook");
    assert_eq!((sites(&page), mac.current_rules().as_str()), (["true", "true"].map(String::from), "allow * *\n"));
}

/// It shows no speeds, unless something uses the network a lot. That takes the place of the bar, because rows that move
/// lead to clicks on the wrong one.
#[test]
fn high_use_leads_to_its_site() {
    let places = [
        "at rr3---sn-a.googlevideo.com 1000000 5000000 200000000 200000000 /Applications/Microsoft Edge.app",
        "at www.facebook.com 100000 0 60000000 60000000 /Applications/Microsoft Edge.app",
    ];
    let mac = FakeDesktop::simple("simple-busy", "allow * *\n", &[&DATA[..], &places].concat());
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.open(address);
        let texts = texts(&page);
        for text in ["8.0 Mbit/s · YouTube", "200.0 MB", "8.0 Mbit/s", "60.0 MB"] {
            assert!(texts.contains(&text.into()), "{text}: {page}");
        }
        assert!(!page.contains("0.80 Mbit/s"), "{page}");
        let rows = page.matches("class=\"share\"").count();
        assert_eq!(page.matches("class=\"bar\"").count() + 1, rows, "each other app has a bar: {page}");
        assert!(page.find("to YouTube").unwrap() < page.find("to Facebook").unwrap(), "{page}");
    }
}

#[test]
fn calls_and_games_have_a_line() {
    let calls = [
        "at - 1000000 0 208400000 208400000 /Applications/Microsoft Edge.app",
        "used 0 0 50000000 50000000 /Applications/FaceTime.app",
        "at - 0 0 50000000 50000000 /Applications/FaceTime.app",
    ];
    let mac = FakeDesktop::simple("simple-calls", "allow * *\n", &[&DATA[..], &calls].concat());
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.open(address);
        let words = texts(&page).join("|");
        assert!(words.contains("|Microsoft Edge|8.0 Mbit/s · Calls, games etc.|268.4 MB|"), "{page}");
        assert!(words.contains("|Calls, games etc.|8.0 Mbit/s|208.4 MB|"), "{page}");
        assert!(words.contains("|FaceTime|50.0 MB|Calls, games etc.|50.0 MB|"), "{page}");
        let switches = ["Microsoft Edge", "Microsoft Edge to Facebook", "FaceTime"];
        assert!(switches.iter().all(|label| tag(&page, label).is_some()), "{page}");
        assert_eq!(state(&page, "Calls, games etc. of FaceTime"), "true");
    }
}

/// Its messages go on then.
#[test]
fn a_switch_blocks_only_the_calls_of_an_app() {
    let calls = "at - 0 0 60000000 60000000 /Applications/Dropbox.app";
    let mac = FakeDesktop::simple("simple-only-calls", "allow * *\n", &[&DATA[..], &[calls]].concat());
    let label = "Calls, games etc. of Dropbox";
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.click(&mac.open(address), label);
        assert_eq!((state(&page, "Dropbox"), state(&page, label)), ("true", "false"));
        assert_eq!(mac.current_rules(), "allow * *\nblock /Applications/Dropbox.app calls\n");
        let page = mac.click(&page, label);
        assert_eq!((state(&page, label), mac.current_rules().as_str()), ("true", "allow * *\n"));
    }
    let mac = mac_with_rule("no-calls-yet", "block /Applications/Dropbox.app calls until 2026-12-22 18:00");
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, label), "false", "it stays, to switch it on again");
    assert!(texts(&page).contains(&"blocked until 18:00".into()), "{page}");
    assert!(tag(&page, "Calls, games etc. of Microsoft Edge").is_none(), "nobody knows of any: {page}");
    let mac =
        mac_with_rule("nothing-but-calls", "block /Applications/Dropbox.app *\nallow /Applications/Dropbox.app calls");
    let page = mac.open("doorman://window/");
    assert!(texts(&page).contains(&"Off, except calls and games".into()), "{page}");
}

fn mac_with_rule(name: &str, rule: &str) -> FakeDesktop {
    mac(name, &format!("allow * *\n{rule}\n"))
}

/// Such as after an alert has allowed it. Then the switch of the app alone would mislead.
#[test]
fn an_app_that_is_off_names_the_sites_that_are_on() {
    let rules = format!("allow * *\nblock {EDGE} *\nallow {EDGE} site:facebook.com\n");
    let mac = mac("exceptions", &rules);
    let page = mac.open("doorman://window/");
    assert_eq!((state(&page, "Microsoft Edge"), state(&page, "Microsoft Edge to Facebook")), ("false", "true"));
    assert!(texts(&page).contains(&"Off, except Facebook".into()), "{page}");
    let page = mac.click(&page, "Microsoft Edge to WhatsApp");
    assert!(texts(&page).contains(&"Off, except Facebook and WhatsApp".into()), "{page}");
    let page = mac.click(&page, "Microsoft Edge");
    assert!(!page.contains("except "), "now it is on: {page}");
}

/// The advanced mode, an alert or a blocklist may have decided about single hosts.
#[test]
fn a_site_is_on_or_off_whatever_the_rules_say_about_its_hosts() {
    let rules =
        format!("allow * *\nblock {EDGE} www.facebook.com\nallow {EDGE} web.whatsapp.com:443\nblock * *.fbcdn.net\n");
    let mut mac = mac("hosts", &rules);
    let (facebook, whatsapp) = ("Microsoft Edge to Facebook", "Microsoft Edge to WhatsApp");
    let page = mac.open("doorman://window/");
    assert_eq!((state(&page, facebook), state(&page, whatsapp)), ("false", "true"));
    assert_eq!(state(&mac.click(&page, facebook), facebook), "true");
    assert_eq!(state(&mac.click(&page, whatsapp), whatsapp), "false");
    let expected = format!(
        "allow * *\nblock * *.fbcdn.net\nallow {EDGE} site:facebook.com\nallow {EDGE} static.xx.fbcdn.net\n\
         block {EDGE} site:web.whatsapp.com\n"
    );
    assert_eq!(mac.current_rules(), expected);

    fs::write(mac.folder.join("doorman.rules"), "allow * *\n").unwrap();
    mac.listed = Blocklist::from("whatsapp.com");
    let page = mac.open("doorman://window/");
    assert!(state(&page, whatsapp) == "false" && texts(&page).contains(&"on a blocklist".into()), "{page}");
    assert_eq!(state(&mac.click(&page, whatsapp), whatsapp), "true");
    assert_eq!(mac.current_rules(), format!("allow * *\nallow {EDGE} site:web.whatsapp.com\n"));
}

/// The middle between on and off would say nothing, and a click on it could only guess.
#[test]
fn what_doorman_would_ask_about_is_no_switch() {
    let mac = mac("ask", "");
    for address in ["doorman://window/", "doorman://window/?menu"] {
        fs::write(mac.folder.join("doorman.rules"), "").unwrap();
        let page = mac.open(address);
        for label in ["Dropbox", "Microsoft Edge to Facebook"] {
            assert!(tag(&page, label).is_none() && choice(&page, label) == "Ask", "{label}: {page}");
        }
        assert!(texts(&page).contains(&"Ask on next connection".into()), "{page}");
        let menu = if address.ends_with("menu") { "menu=&" } else { "" };
        let page = mac.open(&format!("doorman://window/?{menu}app=%2FApplications%2FDropbox.app&set=block"));
        assert!(state(&page, "Dropbox") == "false" && choice(&page, "Microsoft Edge") == "Ask", "{page}");
        assert_eq!(mac.current_rules(), "block /Applications/Dropbox.app *\n");
    }
}

/// People see what is different before they change the whole site, and what would be replaced.
#[test]
fn a_site_with_exceptions_can_be_reviewed() {
    let rules =
        format!("allow * *\nblock {EDGE} www.facebook.com until 2026-12-22 18:00\nblock {EDGE} video.xx.fbcdn.net\n");
    let mac = mac("review", &rules);
    let label = "Review Microsoft Edge to Facebook";
    let menu = mac.open("doorman://window/?menu");
    let page = mac.open("doorman://window/");
    for page in [&page, &menu] {
        assert!(tag(page, "Microsoft Edge to Facebook").is_none(), "neither on nor off: {page}");
        assert!(
            texts(page).contains(&"2 of 3 addresses blocked".into()),
            "also the one that only a rule names: {page}"
        );
    }
    assert_eq!(link(&menu, label).unwrap(), format!("open{}", link(&page, label).unwrap()), "in the window");

    let review = mac.click(&page, label);
    let dialog = review.split_once("role=\"dialog\"").unwrap().1;
    let words = texts(&format!("<main {dialog}")).join("|");
    assert!(words.starts_with("Facebook in Microsoft Edge|2 of 3 addresses blocked|"), "{words}");
    assert!(words.contains("|www.facebook.com|blocked until 18:00|"), "{words}");
    let hosts = ["www.facebook.com", "static.xx.fbcdn.net", "video.xx.fbcdn.net"];
    let states = |page: &str| hosts.map(|host| state(page, &format!("Microsoft Edge to {host}")).to_string());
    assert_eq!(states(&review), ["false", "true", "false"]);
    let replaced = "“Allow all” and “Block all” replace your rules for www.facebook.com and video.xx.fbcdn.net.";
    assert!(words.contains(replaced), "{words}");
    assert!(review.contains("data-live=\"?review="), "it stays open: {review}");
    assert_eq!((link(&review, "Done").as_deref(), mac.current_rules()), (Some("?"), rules.clone()));

    mac.cancels.set(true);
    mac.click(&review, "Allow all…");
    assert_eq!(mac.current_rules(), rules, "nobody has approved it");
    mac.cancels.set(false);
    let one = mac.click(&review, "Microsoft Edge to video.xx.fbcdn.net");
    assert_eq!(states(&one), ["false", "true", "true"], "only this one, and the others stay on the screen");
    let blocked = mac.click(&one, "Block all…");
    assert!(
        state(&blocked, "Microsoft Edge to Facebook") == "false" && !blocked.contains("role=\"dialog\""),
        "{blocked}"
    );
    fs::write(mac.folder.join("doorman.rules"), &rules).unwrap();
    let allowed = mac.click(&review, "Allow all…");
    assert_eq!((state(&allowed, "Microsoft Edge to Facebook"), mac.current_rules().as_str()), ("true", "allow * *\n"));

    let ask = format!("allow {EDGE} www.facebook.com\nallow {EDGE} site:web.whatsapp.com\n");
    fs::write(mac.folder.join("doorman.rules"), ask).unwrap();
    let page = mac.open("doorman://window/");
    assert!(texts(&page).contains(&"1 of 2 addresses allowed".into()), "Doorman asks about the other: {page}");
    assert_eq!(choice(&mac.click(&page, label), "Microsoft Edge to static.xx.fbcdn.net"), "Ask");
    let gone = mac.open("doorman://window/?review=www.facebook.com&app=%2FApplications%2FGone.app");
    assert!(!gone.contains("role=\"dialog\""), "{gone}");
}

#[test]
fn videos_can_be_smaller_on_every_site() {
    let mac = mac("video", "allow * *\n");
    let page = mac.open("doorman://window/");
    assert_eq!(choice(&page, "Video quality"), "Full");
    let page = mac.open("doorman://window/?quality=1.1+Mbit/s");
    assert_eq!(choice(&page, "Video quality"), "About 480p");
    assert_eq!(mac.current_rules(), "allow * *\nslow streaming to 1.1 Mbit/s\n");
    mac.open("doorman://window/?quality=2.5+Mbit/s");
    assert_eq!(mac.current_rules(), "allow * *\nslow streaming to 2.5 Mbit/s\n");
    let instagram = "slow * instagram*.fbcdn.net to 5 Mbit/s\nslow * *.cdninstagram.com to 5 Mbit/s";
    let netflix = "slow * *.nflxvideo.net to 5 Mbit/s";
    for (rules, chosen, note) in [
        ("slow streaming to 3 Mbit/s", "At most 3 Mbit/s", "On streaming sites"),
        (
            &format!("slow streaming to 1.1 Mbit/s\n{instagram}\n{netflix}\nslow * *.googlevideo.com to 3 Mbit/s"),
            "Different speeds",
            "3 sites have a speed of their own. A choice here replaces them.",
        ),
        (
            &format!("{instagram}\n{netflix}"),
            "Different speeds",
            "Instagram and Netflix have a speed of their own. A choice here replaces them.",
        ),
        (
            "slow streaming to 1.1 Mbit/s\nslow * *.googlevideo.com to 3 Mbit/s",
            "Different speeds",
            "YouTube has a speed of its own. A choice here replaces it.",
        ),
    ] {
        fs::write(mac.folder.join("doorman.rules"), format!("allow * *\n{rules}\n")).unwrap();
        let page = mac.open("doorman://window/");
        assert_eq!(choice(&page, "Video quality"), chosen, "{rules}");
        assert!(texts(&page).contains(&note.into()), "{note}: {page}");
    }
    let page = mac.open("doorman://window/?quality=0.7+Mbit/s");
    assert_eq!(choice(&page, "Video quality"), "About 360p", "it applies to every site again");
    assert_eq!(mac.current_rules(), "allow * *\nslow streaming to 0.7 Mbit/s\n");
    let asked = mac.questions.take();
    let expected = "\
make these 2 changes:
1. give every app at *.googlevideo.com its full speed again
2. slow down the videos of all streaming sites to 0.7 Mbit/s";
    assert_eq!((asked.len(), asked[2].as_str()), (3, expected), "one question for each choice");
    assert_eq!(choice(&mac.open("doorman://window/?quality=never"), "Video quality"), "Full");
    assert_eq!(mac.current_rules(), "allow * *\n");
}

/// It had a line for each host instead of one for all streaming sites.
#[test]
fn the_video_quality_of_doorman_0_3_still_counts() {
    let hosts = "*.googlevideo.com video*.fbcdn.net *.cdninstagram.com instagram*.fbcdn.net v*.tiktok.com video.twimg.com *.nflxvideo.net *.ttvnw.net";
    let lines: String = hosts.split(' ').map(|host| format!("slow * {host} to 1.1 Mbit/s\n")).collect();
    let mac = mac("old-video", &format!("allow * *\n{lines}"));
    assert_eq!(choice(&mac.open("doorman://window/"), "Video quality"), "About 480p");
    assert_eq!(choice(&mac.open("doorman://window/?quality=2.5+Mbit/s"), "Video quality"), "About 720p");
    assert_eq!(mac.current_rules(), "allow * *\nslow streaming to 2.5 Mbit/s\n");
}

/// Someone fills in both before macOS asks, once. Until then, nothing changes.
#[test]
fn a_new_limit_needs_one_approval() {
    let mac = mac("limit", "allow * *\n");
    let page = mac.open("doorman://window/");
    assert!(texts(&page).contains(&"Then every app stops".into()), "{page}");
    let page = mac.click(&page, "Set a limit…");
    assert_eq!((choice(&page, "Amount"), choice(&page, "Duration")), ("1 GB", "For 24 hours"));
    assert!(page.contains("name=\"limit\""), "a choice only shows what it would mean: {page}");
    for (amount, time, chosen, end) in [
        ("500 MB", "a day", ("500 MB", "Each day"), "Renews at midnight"),
        ("2 GB", "a month", ("2 GB", "Each month"), "Renews on 1 January"),
        ("5 GB", "for 7 days", ("5 GB", "For 7 days"), "Ends on 29 December at 16:00"),
        ("1 GB", "until midnight", ("1 GB", "Until midnight"), "Ends at midnight"),
        ("500 MB", "a day", ("500 MB", "Each day"), "Renews at midnight"),
    ] {
        let page = mac.open(&editor(amount, time));
        assert_eq!((choice(&page, "Amount"), choice(&page, "Duration")), chosen);
        let words = texts(&page).join("|");
        assert!(words.contains(&format!("|{amount} available from now|{end}|")), "{words}");
        assert!(
            page.contains(&format!(
                "data-live=\"{}\"",
                editor(amount, time).replace("doorman://window/", "").replace('&', "&amp;")
            )),
            "it stays open: {page}"
        );
    }
    assert!(mac.current_rules() == "allow * *\n" && mac.questions.borrow().is_empty());

    let page = mac.click(&mac.open(&editor("500 MB", "a day")), "Set 500 MB limit…");
    assert_eq!(*mac.questions.borrow(), ["limit the profile “Default” to 500 MB a day"]);
    let limit = mac.current_limit().unwrap();
    assert_eq!((limit.bytes, limit.period, limit.until), (500_000_000, Period::Day, None));
    assert!(!page.contains("aria-label=\"Amount\""), "{page}");
    assert!(texts(&mac.open("doorman://window/")).contains(&"500 MB each day".into()));
}

fn editor(amount: &str, time: &str) -> String {
    format!("doorman://window/?limit=&amount={}&time={}", amount.replace(' ', "+"), time.replace(' ', "+"))
}

const LIMIT: &str = "1 GB from 2026-12-22 14:05 until 2026-12-23 14:05";

/// So much of the limit is used.
fn mac_with_limit(name: &str, used: u64, limit: &str) -> FakeDesktop {
    let usage = format!("limit {used} {limit}");
    let rules = format!("allow * *\nlimit {limit}\n");
    FakeDesktop::simple(&format!("simple-{name}"), &rules, &[&DATA[..], &[&usage]].concat())
}

#[test]
fn a_limit_says_what_is_left_and_until_when() {
    for (index, (used, limit, left, end)) in [
        (424_000_000, LIMIT, "576.0 MB left|of 1 GB", "Ends tomorrow at 14:05"),
        (120_000_000, "300 MB a day", "180.0 MB left|of 300 MB", "Renews at midnight"),
        (0, "2 GB a month", "2.00 GB left|of 2 GB", "Renews on 1 January"),
        (
            0,
            "2 GB from 2026-12-22 14:05 until 2026-12-25 18:00",
            "2.00 GB left|of 2 GB",
            "Ends on 25 December at 18:00",
        ),
        (0, "2 GB from 2026-12-22 14:05 until 2026-12-22 18:00", "2.00 GB left|of 2 GB", "Ends at 18:00"),
        (
            0,
            "1 GB a day from 2026-12-22 14:05 until 2026-12-25 18:00",
            "1.00 GB left|of 1 GB",
            "Renews at midnight, ends on 25 December at 18:00",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mac = mac_with_limit(&format!("left-{index}"), used, limit);
        for address in ["doorman://window/", "doorman://window/?menu"] {
            let words = texts(&mac.open(address)).join("|");
            assert!(words.contains(&format!("|{left}|{end}|")), "{left}, {end}: {words}");
        }
    }
    let mac = mac_with_limit("reached", 300_000_000, "300 MB a day");
    let reached = "The limit of 300 MB is reached, so apps can’t connect until tomorrow.";
    assert!(texts(&mac.open("doorman://window/")).contains(&reached.into()), "{}", mac.open("doorman://window/"));
}

/// That isn't more on top of what is left, so it doesn't say so.
#[test]
fn a_limit_can_start_again() {
    let mac = mac_with_limit("again", 424_000_000, LIMIT);
    assert_eq!(link(&mac.open("doorman://window/?menu"), "Edit limit…").as_deref(), Some("open?limit"));
    let page = mac.click(&mac.open("doorman://window/"), "Edit limit…");
    assert_eq!((choice(&page, "Amount"), choice(&page, "Duration")), ("1 GB", "For 24 hours"));
    let words = texts(&page).join("|");
    assert!(words.contains("|576.0 MB left|of 1 GB|Ends tomorrow at 14:05|"), "that still counts: {words}");
    assert!(words.contains("|1 GB available from now|Ends tomorrow at 16:00|"), "{words}");
    assert!(words.contains("The count starts at zero. What is left now isn’t added."), "{words}");

    let before = mac.current_rules();
    assert_eq!(link(&page, "Cancel").as_deref(), Some("?"));
    mac.cancels.set(true);
    let cancelled = mac.click(&page, "Restart 1 GB limit…");
    assert_eq!(mac.current_rules(), before, "the count and the end stay");
    assert!(texts(&cancelled).join("|").contains("|576.0 MB left|of 1 GB|Ends tomorrow at 14:05|"), "{cancelled}");
    mac.cancels.set(false);
    mac.click(&page, "Restart 1 GB limit…");
    let limit = mac.current_limit().unwrap();
    assert_eq!(limit.from, Some("2026-12-22 16:00".parse().unwrap()), "it counts from now on");
    assert_eq!(limit.until, Some("2026-12-23 16:00".parse().unwrap()));
    assert_eq!(mac.questions.borrow().len(), 2, "one for each time that someone wanted it");
}

/// Then people want to go on, and not to edit something.
#[test]
fn a_limit_that_is_reached_leads_to_a_new_one() {
    let mac = mac_with_limit("reached-again", 1_000_000_000, LIMIT);
    let reached = "The limit of 1 GB is reached, so apps can’t connect until tomorrow 14:05.";
    for address in ["doorman://window/", "doorman://window/?menu"] {
        let page = mac.open(address);
        assert!(texts(&page).contains(&reached.into()), "{page}");
        assert!(link(&page, "Restart 1 GB limit…").unwrap().ends_with("?limit"), "{page}");
    }
}

#[test]
fn a_limit_can_go_away() {
    let mac = mac_with_limit("none", 0, "500 MB a day");
    let page = mac.click(&mac.open("doorman://window/?limit"), "Cancel");
    assert!(!page.contains("aria-label=\"Amount\"") && mac.questions.borrow().is_empty(), "{page}");
    let page = mac.open(&editor("none", "a day"));
    assert!(texts(&page).join("|").contains("|No limit|Apps can use as much data as they want.|"), "{page}");
    assert!(page.contains("name=\"time\" value=\"a day\""), "it is there again with another amount: {page}");
    mac.click(&page, "Remove the limit…");
    assert_eq!(mac.current_rules(), "allow * *\n");
    assert_eq!(*mac.questions.borrow(), ["remove the limit of the profile “Default”"]);
}

/// Someone has filled these in elsewhere.
#[test]
fn the_editor_has_every_present_limit() {
    for (index, (limit, amount, time)) in [
        ("300 MB a day", "300 MB", "Each day"),
        ("2 GB from 2026-12-22 14:05 until 2026-12-25 18:00", "2 GB", "Until 25 December 18:00"),
        ("1 GB a day from 2026-12-22 14:05 until 2026-12-25 18:00", "1 GB", "Each day until 25 December 18:00"),
    ]
    .into_iter()
    .enumerate()
    {
        let mac = mac_with_limit(&format!("present-{index}"), 0, limit);
        let page = mac.open("doorman://window/?limit");
        assert_eq!((choice(&page, "Amount"), choice(&page, "Duration")), (amount, time), "{limit}");
        assert!(link(&page, &format!("Restart {amount} limit…")).is_some(), "{page}");
    }
}

#[test]
fn ads_can_be_off() {
    let mut mac = mac("ads", "allow * *\n");
    let in_use = || ListsInUse::new(mac.folder.join("doorman.rules")).list().unwrap().len();
    let usual = Purpose::Ads.lists().iter().filter(|list| list.is_usual).count();
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "Block ads and trackers"), "false");
    let page = mac.click(&page, "Block ads and trackers");
    assert_eq!((state(&page, "Block ads and trackers"), in_use()), ("true", usual));
    mac.click(&page, "Block ads and trackers");
    assert_eq!(in_use(), 0);
    let list = "“Ads, trackers and malware”";
    let expected = [format!("block what is on the list {list}"), format!("no longer block what is on the list {list}")];
    assert_eq!(*mac.questions.borrow(), expected);

    mac.click(&mac.open("doorman://window/"), "Block ads and trackers");
    mac.blocklists = vec!["Ads, trackers and malware\t91974\t-\t-\t-\t-\t-".parse().unwrap()];
    assert!(texts(&mac.open("doorman://window/")).contains(&"91,974 hosts".into()));
    mac.blocklists = vec!["Ads, trackers and malware\t0\t-\t-\t-\t-\tno network".parse().unwrap()];
    assert!(texts(&mac.open("doorman://window/")).contains(&"Couldn’t download the list. no network".into()));
}

/// Without a profile, Doorman does nothing. Then there is nothing else to change.
#[test]
fn doorman_can_be_off() {
    let mac = mac("no-profile", "allow * *\nblock /Applications/Dropbox.app *\n");
    let note = "Doorman is off, so every app can connect. Choose a profile to turn it on.".to_string();
    for address in ["doorman://window/?", "doorman://window/?menu&"] {
        let page = mac.open(address);
        let data = texts(&page)[0].clone();
        assert!(choice(&page, "Profile") == "Default" && !texts(&page).contains(&note));
        let page = mac.open(&format!("{address}use="));
        assert_eq!((choice(&page, "Profile"), &texts(&page)[0]), ("Off", &data), "it still says what apps have used");
        assert!(texts(&page).contains(&note) && !page.contains("role=\"checkbox\""), "{page}");
        assert!(!page.contains("Data limit") && !page.contains("Dropbox"), "{page}");
        let page = mac.open(&format!("{address}use=Default"));
        assert!(choice(&page, "Profile") == "Default" && link(&page, "Dropbox").is_some());
        let off = "turn itself off, so that every app can connect";
        assert_eq!(mac.questions.take(), [off, "use the profile “Default”"]);
    }
}

#[test]
fn the_profile_can_change() {
    let mac = mac("profile", "allow * *\n");
    mac.pages().open("doorman://window/?mode=advanced");
    mac.pages().open("doorman://window/?add=Travel&kind=allow-list");
    let page = mac.click(&mac.open("doorman://window/"), "Simple");
    assert_eq!(choice(&page, "Profile"), "Default");
    for address in ["doorman://window/?use=Travel", "doorman://window/?menu"] {
        assert_eq!(choice(&mac.open(address), "Profile"), "Travel");
    }
}

#[test]
fn the_time_can_be_the_session_or_the_month() {
    let mac = mac("time", "allow * *\n");
    assert_eq!(choice(&mac.open("doorman://window/"), "Time"), "today");
    let page = mac.open("doorman://window/?menu-data=session");
    assert_eq!(choice(&page, "Time"), "this session");
    assert!(texts(&page).contains(&"5.0 MB".into()) && texts(&page).contains(&"8.0 MB".into()), "{page}");
    assert_eq!(choice(&mac.open("doorman://window/?menu"), "Time"), "this session");
}

/// It has the app as its address.
#[test]
fn a_notification_leads_to_its_app() {
    let mac = mac("notification", "allow * *\n");
    let page = mac.open("doorman://window/?app=%2FApplications%2FMicrosoft+Edge.app#clicked");
    let entry = page.split("<div class=\"entry\"").find(|part| part.contains("id=\"clicked\"")).unwrap();
    assert!(entry.contains("Microsoft Edge") && entry.contains("<details open"), "{page}");
}

#[test]
fn says_what_went_wrong() {
    let mut mac = mac("wrong", "allow * *\n");
    let page = mac.open("doorman://window/?use=Nobody");
    assert!(page.contains("role=\"alert\"") && page.contains("there is no profile Nobody"), "{page}");
    assert!(link(&page, "Dropbox").is_some(), "everything else is still there");
    mac.activity = None;
    for address in ["doorman://window/", "doorman://window/?menu"] {
        assert!(mac.open(address).contains("Doorman isn’t running, so every app can connect."));
    }
}

/// Nobody should have to look for it.
#[test]
fn what_an_ai_has_changed_is_on_the_first_page() {
    let mac = mac("ai", "allow * *\n");
    let rules = mac.folder.join("doorman.rules");
    let changes = AiChanges::new(&rules);
    AiApps::new(&rules).add(&EDGE.parse().unwrap()).unwrap();
    let make = |words: &str| {
        let options = Options::parse(command_line::split(words).unwrap()).unwrap();
        changes.make(options.step, "/opt/claude", "2026-12-22 14:01:00".parse().unwrap()).unwrap()
    };
    assert!(!mac.open("doorman://window/").contains("Changed by an AI"));
    make(&format!("block '{EDGE}' ads.example.com"));
    make(&format!("block '{EDGE}' example.net"));
    make(&format!("block '{EDGE}' example.org"));
    let page = mac.open("doorman://window/");
    assert!(
        texts(&page).contains(&"Changed by an AI".into()) && page.contains("Microsoft Edge is blocked at example.org")
    );
    let page = mac.click(&page, "Take back: Microsoft Edge is blocked at example.org");
    let others = format!("block {EDGE} ads.example.com\nblock {EDGE} example.net\n");
    assert_eq!(mac.current_rules(), format!("allow * *\n{others}"));
    let page = mac.click(&page, "Take all back");
    assert!(mac.current_rules() == "allow * *\n" && !page.contains("Changed by an AI"), "{page}");
    assert!(mac.questions.borrow().is_empty(), "that only goes back to what someone has approved");
}
