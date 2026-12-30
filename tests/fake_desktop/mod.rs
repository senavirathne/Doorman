//! A stand-in for the Mac, and what tests do with a page.

#![allow(dead_code, reason = "not every test uses all of it")]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use doorman::{
    Activity, AppPath, Blocklist, BlocklistStatus, Changes, Connection, Countries, DayUse, Days, Desktop, Limit,
    LogSize, LoggedConnection, Moment, Options, Pages, Profiles, Question, Router, Rules, Settings, Subject, read_text,
};

/// A stand-in for the Mac. It changes files in a folder of its own, and notes what someone would have to approve.
pub struct FakeDesktop {
    pub folder: PathBuf,
    pub activity: Option<Activity>,
    pub choice: Option<AppPath>,
    /// The text of each question.
    pub questions: RefCell<Vec<String>>,
    /// Lines of the log. The number only tells whoever reads the test how many days it takes to go back to them.
    pub log: Vec<(u16, LoggedConnection)>,
    /// What comes in while someone looks at a page.
    pub new_lines: RefCell<Vec<LoggedConnection>>,
    /// Which days a page has asked for.
    pub reads: RefCell<Vec<String>>,
    pub copied: RefCell<String>,
    pub saved: RefCell<Vec<(String, String)>>,
    pub history: Vec<DayUse>,
    pub routers: Vec<Router>,
    pub blocklists: Vec<BlocklistStatus>,
    /// Whether someone has looked for new versions of them.
    pub has_updated: Cell<bool>,
    /// Whether someone has begun another session.
    pub has_new_session: Cell<bool>,
    /// What is on them.
    pub listed: Blocklist,
    pub countries: Countries,
    pub clipboard: Option<String>,
    /// The text of the file that the user picks.
    pub file: Option<String>,
    /// Whether the firewall runs.
    pub runs: Cell<bool>,
    pub has_quit: Cell<bool>,
    pub hides_icon: bool,
    /// Whether the user cancels each question.
    pub cancels: Cell<bool>,
    /// What happens in the app while macOS asks.
    pub while_asking: RefCell<Option<Box<dyn Fn()>>>,
}

impl Desktop for &FakeDesktop {
    fn activity(&self) -> Option<Activity> {
        self.activity.clone().filter(|_| self.runs.get())
    }

    fn change(&self, words: &[String]) -> Result<bool, String> {
        let step = Options::parse(words).map_err(|error| error.to_string())?.step;
        let router = || Err(io::Error::other("this Mac isn't on a network"));
        let (rules, settings) = (self.folder.join("doorman.rules"), Some(Settings::load(&self.folder)));
        let changes = Changes { rules: &rules, now: self.now(), router: &router, file: &read_text, settings };
        // Going back to what someone has approved needs no approval.
        if words[0] != "undo" {
            self.questions.borrow_mut().push(Question::new(&step, &changes, self.log_size().as_ref(), "")?.text);
            if let Some(happens) = &*self.while_asking.borrow() {
                happens();
            }
            if self.cancels.get() {
                return Ok(false);
            }
        }
        if words[0] == "quit" || words[0] == "uninstall" {
            self.runs.set(false);
            return Ok(true);
        }
        changes.make(step.real()).map(|_| true).map_err(|error| error.to_string())
    }

    fn start(&self) -> Result<(), String> {
        self.runs.set(true);
        Ok(())
    }

    fn quit(&self) {
        self.has_quit.set(true);
    }

    fn hides_icon(&self) -> bool {
        self.hides_icon
    }

    fn choose_app(&self) -> Option<AppPath> {
        self.choice.clone()
    }

    fn connections(&self, days: Days) -> Option<Box<dyn Iterator<Item = LoggedConnection> + '_>> {
        self.activity.as_ref()?;
        self.reads.borrow_mut().push(days.to_string());
        let days = days.range(self.now().day);
        let lines = self.log.iter().map(|(_, line)| line.clone()).chain(self.new_lines.borrow().clone());
        Some(Box::new(lines.filter(move |line| days.contains(&line.start.day))))
    }

    fn data_history(&self, days: u16) -> Option<Vec<DayUse>> {
        assert_eq!(days, 366, "from the start of the month a year ago");
        self.activity.as_ref().map(|_| self.history.clone())
    }

    fn now(&self) -> Moment {
        "2026-12-22 16:00:00".parse().unwrap()
    }

    /// Of an example, unless the test has a log.
    fn log_size(&self) -> Option<LogSize> {
        self.activity.as_ref()?;
        if self.log.is_empty() {
            return "2026-12-01 5000000\n2026-12-15 5000000\n2026-12-22 2300000\n".parse().ok();
        }
        let mut days = BTreeMap::new();
        self.log.iter().for_each(|(_, line)| *days.entry(line.start.day).or_default() += line.to_string().len() as u64);
        Some(LogSize(days.into_iter().collect()))
    }

    fn countries(&self) -> &Countries {
        &self.countries
    }

    fn blocklists(&self) -> Vec<BlocklistStatus> {
        self.blocklists.clone()
    }

    fn update_blocklists(&self) {
        self.has_updated.set(true);
    }

    fn begin_session(&self) {
        self.has_new_session.set(true);
    }

    fn listed(&self, connections: &[Connection]) -> Vec<Option<Subject>> {
        connections.iter().map(|connection| self.listed.find(connection, None)).collect()
    }

    fn routers(&self) -> Vec<Router> {
        self.routers.clone()
    }

    fn folder(&self) -> PathBuf {
        self.folder.clone()
    }

    fn paste(&self) -> Option<String> {
        self.clipboard.clone()
    }

    fn open_file(&self) -> Result<Option<String>, String> {
        Ok(self.file.clone())
    }

    fn output(&self, words: &[&str]) -> Result<String, String> {
        if self.runs.get() { Ok(format!("output of {}", words.join(" "))) } else { Err("The firewall is off.".into()) }
    }

    fn copy(&self, text: &str) {
        *self.copied.borrow_mut() = text.to_string();
    }

    fn save(&self, name: &str, contents: &str) -> Result<bool, String> {
        if self.cancels.get() {
            return Ok(false);
        }
        self.saved.borrow_mut().push((name.to_string(), contents.to_string()));
        Ok(true)
    }
}

impl FakeDesktop {
    /// Someone who uses the advanced mode.
    pub fn new(name: &str, rules: &str, activity: &[&str]) -> Self {
        let desktop = Self::simple(name, rules, activity);
        fs::write(desktop.folder.join("settings"), "mode advanced\n").unwrap();
        desktop
    }

    /// As Doorman is at first.
    pub fn simple(name: &str, rules: &str, activity: &[&str]) -> Self {
        let folder = std::env::temp_dir().join(format!("doorman-pages-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("doorman.rules"), rules).unwrap();
        let activity = Some(activity.join("\n").parse().unwrap());
        let (choice, questions, log) = (None, RefCell::default(), Vec::new());
        let (copied, saved, history, routers) = (RefCell::default(), RefCell::default(), Vec::new(), Vec::new());
        let (blocklists, listed, clipboard, file) = (Vec::new(), Blocklist::default(), None, None);
        // Everything from 1.1.0.0 to 2.2.255.255 is in Sri Lanka.
        let countries = Countries::from(&b"\0\0\0\x02\x01\x01\0\0LK\x02\x03\0\0\0\0"[..]);
        Self {
            folder,
            activity,
            choice,
            questions,
            log,
            new_lines: RefCell::default(),
            reads: RefCell::default(),
            copied,
            saved,
            history,
            routers,
            blocklists,
            has_updated: Cell::default(),
            has_new_session: Cell::default(),
            listed,
            countries,
            clipboard,
            file,
            runs: Cell::new(true),
            has_quit: Cell::default(),
            hides_icon: false,
            cancels: Cell::default(),
            while_asking: RefCell::default(),
        }
    }

    pub fn pages(&self) -> Pages<&Self> {
        Pages::new(Profiles::new(self.folder.join("doorman.rules")), self)
    }

    pub fn open(&self, address: &str) -> String {
        open(&self.pages(), address)
    }

    /// Follows the link with this label, as shown on the page.
    pub fn click(&self, page: &str, label: &str) -> String {
        self.open(&link(page, label).unwrap_or_else(|| panic!("no link {label:?} in {page}")))
    }

    pub fn rules(&self, profile: &str) -> String {
        fs::read_to_string(self.folder.join("doorman.profiles").join(format!("{profile}.rules"))).unwrap()
    }

    pub fn current_rules(&self) -> String {
        fs::read_to_string(self.folder.join("doorman.rules")).unwrap()
    }

    /// Its start is without the second, like its end.
    pub fn current_limit(&self) -> Option<Limit> {
        let limit = self.current_rules().parse::<Rules>().unwrap().limit()?;
        Some(Limit { from: limit.from.map(|from| Moment { second: 0, ..from }), ..limit })
    }
}

pub fn open(pages: &Pages<&FakeDesktop>, address: &str) -> String {
    let answer = pages.open(address);
    assert_eq!(answer.content_type, "text/html");
    answer.body
}

impl Drop for FakeDesktop {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.folder).unwrap();
    }
}

/// The start tag of the element with this label or text.
pub fn tag<'a>(page: &'a str, label: &str) -> Option<&'a str> {
    let tags = page.split('<').filter_map(|element| element.split_once('>'));
    let label_attribute = format!("aria-label=\"{label}\"");
    tags.filter(|(tag, _)| tag.starts_with("a ") || tag.starts_with("button"))
        .find(|(tag, text)| text.trim() == label || tag.contains(&label_attribute))
        .map(|(tag, _)| tag)
}

pub fn link(page: &str, label: &str) -> Option<String> {
    let (_, rest) = tag(page, label)?.split_once("href=\"")?;
    Some(rest.split_once('"')?.0.replace("&amp;", "&"))
}

/// The page from the element with this label on, for what is there more than once.
pub fn from(page: &str, label: &str) -> String {
    let rest = page.split_once(&format!("aria-label=\"{label}\"")).unwrap_or_else(|| panic!("no {label} in {page}")).1;
    format!("<main {rest}")
}

/// Whether the switch with this label is "true" or "false".
pub fn state<'a>(page: &'a str, label: &str) -> &'a str {
    let (_, rest) =
        tag(page, label).unwrap_or_else(|| panic!("no {label:?} in {page}")).split_once("aria-checked=\"").unwrap();
    rest.split_once('"').unwrap().0
}

/// What is on the page, without the navigation.
pub fn texts(page: &str) -> Vec<String> {
    let main = page.split_once("<main").unwrap().1;
    let texts = main.split('<').filter_map(|part| Some(part.split_once('>')?.1.trim().to_string()));
    texts.filter(|text| !text.is_empty()).collect()
}

/// The value that a list of choices with this label shows.
pub fn choice<'a>(page: &'a str, label: &str) -> &'a str {
    let list = page.split_once(&format!("aria-label=\"{label}\"")).unwrap_or_else(|| panic!("no {label} in {page}")).1;
    let (_, option) = list.split_once("</select>").unwrap().0.split_once(" selected").unwrap();
    option.split_once('>').unwrap().1.split_once('<').unwrap().0
}
