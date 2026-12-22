//! The pages of Doorman's window. The tests click links and fill in forms, and the real command does the work.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use doorman::{Activity, AppPath, Desktop, Pages, Profiles};

/// A stand-in for the Mac. It changes files in a folder of its own, and never asks for a password.
struct FakeDesktop {
    folder: PathBuf,
    activity: Option<Activity>,
    choice: Option<AppPath>,
    purposes: RefCell<Vec<String>>,
}

impl Desktop for &FakeDesktop {
    fn activity(&self) -> Option<Activity> {
        self.activity.clone()
    }

    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String> {
        self.purposes.borrow_mut().push(purpose.to_string());
        let output = Command::new(env!("CARGO_BIN_EXE_doorman")).args(arguments).output().unwrap();
        if output.status.success() { Ok(()) } else { Err(String::from_utf8(output.stderr).unwrap()) }
    }

    fn choose_app(&self) -> Option<AppPath> {
        self.choice.clone()
    }
}

impl FakeDesktop {
    fn new(name: &str, rules: &str, activity: &[&str]) -> Self {
        let folder = std::env::temp_dir().join(format!("doorman-pages-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("doorman.rules"), rules).unwrap();
        let activity = Some(activity.join("\n").parse().unwrap());
        Self { folder, activity, choice: None, purposes: RefCell::default() }
    }

    fn open(&self, address: &str) -> String {
        let answer = Pages::new(Profiles::new(self.folder.join("doorman.rules")), self).open(address);
        assert_eq!(answer.content_type, "text/html");
        answer.body
    }

    /// Follows the link with this label, as shown on the page.
    fn click(&self, page: &str, label: &str) -> String {
        self.open(&link(page, label).unwrap_or_else(|| panic!("no link {label:?} in {page}")))
    }

    fn rules(&self, profile: &str) -> String {
        fs::read_to_string(self.folder.join("doorman.profiles").join(format!("{profile}.rules"))).unwrap()
    }

    fn current_rules(&self) -> String {
        fs::read_to_string(self.folder.join("doorman.rules")).unwrap()
    }
}

impl Drop for FakeDesktop {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.folder).unwrap();
    }
}

/// The start tag of the element with this label or text.
fn tag<'a>(page: &'a str, label: &str) -> Option<&'a str> {
    let tags = page.split('<').filter_map(|element| element.split_once('>'));
    let label_attribute = format!("aria-label=\"{label}\"");
    tags.filter(|(tag, _)| tag.starts_with("a ") || tag.starts_with("button"))
        .find(|(tag, text)| text.trim() == label || tag.contains(&label_attribute))
        .map(|(tag, _)| tag)
}

fn link(page: &str, label: &str) -> Option<String> {
    let (_, rest) = tag(page, label)?.split_once("href=\"")?;
    Some(rest.split_once('"')?.0.replace("&amp;", "&"))
}

/// Whether the switch with this label is "true", "false" or "mixed".
fn state<'a>(page: &'a str, label: &str) -> &'a str {
    let (_, rest) =
        tag(page, label).unwrap_or_else(|| panic!("no {label:?} in {page}")).split_once("aria-checked=\"").unwrap();
    rest.split_once('"').unwrap().0
}

#[test]
fn a_switch_blocks_an_app_in_a_block_list() {
    let mac = FakeDesktop::new("block", "allow * *\n", &["allow /usr/bin/curl example.com:443"]);
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "curl"), "true");
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("false", "allow * *\nblock /usr/bin/curl *\n"));
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("true", "allow * *\n"));
    assert_eq!(mac.purposes.borrow()[0], "Doorman will change the profile Default:\nblock /usr/bin/curl *");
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
#[test]
fn an_app_can_go_back_to_being_asked_about() {
    let mac = FakeDesktop::new("ask", "", &["allow /usr/bin/curl example.com:443"]);
    let page = mac.open("doorman://window/");
    assert_eq!(state(&page, "curl"), "mixed");
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("true", "allow /usr/bin/curl *\n"));
    let page = mac.click(&page, "curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("false", "block /usr/bin/curl *\n"));
    let page = mac.click(&page, "Ask again about curl");
    assert_eq!((state(&page, "curl"), mac.current_rules().as_str()), ("mixed", ""));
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

const DATA: [&str; 3] = [
    "used 0 5000 5000 /usr/bin/curl",
    "used 1100000 210300000 1254000000 /Applications/Google Chrome.app",
    "used 0 0 3000000000 /Applications/Dropbox.app",
];

#[test]
fn the_data_page_starts_with_the_app_that_used_the_most() {
    let mac = FakeDesktop::new("data", "allow * *\n", &DATA);
    let texts = |page: &str| -> Vec<String> {
        let main = page.split_once("<main").unwrap().1;
        main.split('<')
            .filter_map(|part| Some(part.split_once('>')?.1.trim().to_string()))
            .filter(|text| !text.is_empty())
            .collect()
    };
    let today = mac.click(&mac.open("doorman://window/"), "Data use");
    let expected = ["Google Chrome", "210.3 MB", "1.1 MB/s", "curl", "5 KB"];
    assert!(texts(&today).windows(5).any(|part| part == expected), "{today}");
    assert!(!today.contains("Dropbox"), "it has used nothing today");
    assert!(texts(&today).contains(&"210.3 MB in total, 1.1 MB/s now".to_string()), "{today}");
    let month = mac.click(&today, "This month");
    let expected = ["Dropbox", "3.00 GB", "Google Chrome", "1.25 GB", "1.1 MB/s", "curl", "5 KB"];
    assert!(texts(&month).windows(7).any(|part| part == expected), "{month}");
}

#[test]
fn the_data_page_leads_to_an_apps_switch() {
    let mac = FakeDesktop::new("data-link", "allow * *\n", &DATA);
    let page = mac.click(&mac.open("doorman://window/?data"), "Google Chrome");
    assert!(page.contains("<h1>Default</h1>") && page.contains("210.3 MB today"), "{page}");
    assert_eq!(state(&page, "Google Chrome"), "true");
    assert_eq!(state(&page, "Dropbox"), "true", "it has no connection or rule, but it used data this month");
    assert!(mac.purposes.borrow().is_empty());
}

#[test]
fn says_what_went_wrong() {
    let mut mac = FakeDesktop::new("errors", "allow * *\n", &[]);
    mac.open("doorman://window/?add=Travel&kind=ask");
    assert!(mac.open("doorman://window/?add=Travel&kind=ask").contains("there already is a profile Travel"));
    assert!(mac.open("doorman://window/?add=a%2Fb&kind=ask").contains("can’t be the name of a profile"));
    assert!(!mac.open("doorman://window/").contains("Doorman is off"));
    mac.activity = None;
    assert!(mac.open("doorman://window/").contains("Doorman is off"));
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
