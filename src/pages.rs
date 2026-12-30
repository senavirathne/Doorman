//! The pages of Doorman's window, and of the menu below its icon. Each mode has a design of its own.
//!
//! The window works like a web browser. Each click opens an address, which may ask for a change, and the
//! answer is the page to show next.

mod about;
mod answer;
mod at_once;
mod back;
mod blocklists;
mod browse;
mod connections;
mod data;
mod for_ai;
mod limit;
mod limit_editor;
mod map;
mod menu;
mod new_profile;
mod overview;
mod past;
mod pause;
mod privacy;
mod profile;
mod report;
mod review;
mod rules;
mod schedule;
mod settings;
mod simple;
mod speed;
mod state;
mod streaming;
mod table;
mod terminal;
mod wanted;
mod warnings;
mod why;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Instant;

use form_urlencoded::Serializer;
use maud::{DOCTYPE, Html, html};

use self::answer::{Answer, Asked, Control, said};
use self::blocklists::Draft;
use self::connections::Selection;
use self::past::Past;
use self::settings::asks_to_keep_all;
use self::simple::Simple;
use self::state::Loading;
use self::wanted::web_link;
pub use self::wanted::{LETTER, TASKBAR_SETTINGS, Wanted, cache_control};
use self::warnings::Known;
use crate::options::wrong_address;
use crate::protection::without_firewall;
use crate::report::Lines;
use crate::{
    ACTIVITY_SOCKET, Action, Activity, App, AppPath, BlocklistStatus, Choice, Connection, Countries, DayUse, Days,
    Destination, Dismissed, End, Host, Kind, LogSize, LoggedConnection, Mode, Moment, OS, PC, Profile, ProfileName,
    Profiles, Protection, Router, Rule, RuleUses, Rules, Subject, Tallies, Timetable, command_line, for_this_system,
    typed_site, user_folder,
};

/// What the window needs from the system. What the firewall says comes the same way everywhere, and tests have their own.
pub trait Desktop {
    /// None if the firewall is off.
    fn activity(&self) -> Option<Activity> {
        Activity::read(ACTIVITY_SOCKET).ok()
    }

    /// The apps' data on each of the last days, today included. None if the firewall is off.
    fn data_history(&self, days: u16) -> Option<Vec<DayUse>> {
        DayUse::read(ACTIVITY_SOCKET, days).ok()
    }

    fn now(&self) -> Moment {
        Moment::now()
    }

    /// What the firewall has of the blocklists in use. None if it is off.
    fn blocklists(&self) -> Vec<BlocklistStatus> {
        BlocklistStatus::read(ACTIVITY_SOCKET).unwrap_or_default()
    }

    /// Has the firewall look for new versions of the blocklists now.
    fn update_blocklists(&self) {
        let _ = BlocklistStatus::update(ACTIVITY_SOCKET); // the page says it if Doorman is off
    }

    /// Has the firewall count the data of the session from zero.
    fn begin_session(&self) {
        let _ = Activity::begin_session(ACTIVITY_SOCKET); // the page says it if Doorman is off
    }

    /// What the entries of blocklists are about that cover each of these connections.
    fn listed(&self, connections: &[Connection]) -> Vec<Option<Subject>> {
        crate::listed(ACTIVITY_SOCKET, connections).unwrap_or_default()
    }

    /// Those that connect this computer to the internet. None if the firewall is off.
    fn routers(&self) -> Vec<Router> {
        Router::read(ACTIVITY_SOCKET).unwrap_or_default()
    }

    /// Tells where addresses are.
    fn countries(&self) -> &Countries {
        Countries::shipped()
    }

    /// What the log has for each day. None if the firewall is off.
    fn log_size(&self) -> Option<LogSize> {
        LogSize::read(ACTIVITY_SOCKET).ok()
    }

    /// Where Doorman keeps files for this user.
    fn folder(&self) -> PathBuf {
        user_folder()
    }

    /// Goes through the log of these days. The open connections come last. None if the firewall is off.
    fn connections(&self, days: Days) -> Option<Box<dyn Iterator<Item = LoggedConnection> + '_>>;

    /// Has the firewall change something, given the words of a command. Someone has to approve it first, which can take a
    /// while. Says whether they have.
    fn change(&self, words: &[String]) -> Result<bool, String>;

    /// Starts the firewall after it has quit. The system asks for an approval first.
    fn start(&self) -> Result<(), String>;

    /// Whether the system hides Doorman's icon, so that nobody sees at a glance whether Doorman works.
    fn hides_icon(&self) -> bool {
        false
    }

    /// Has the user pick an app. None if they cancel.
    fn choose_app(&self) -> Option<AppPath>;

    /// What a command prints that changes nothing, such as `["log", "7"]`.
    fn output(&self, words: &[&str]) -> Result<String, String>;

    /// Puts the text on the clipboard.
    fn copy(&self, text: &str);

    /// The text on the clipboard.
    fn paste(&self) -> Option<String>;

    /// Has the user pick a text file, and returns its text. None if they cancel.
    fn open_file(&self) -> Result<Option<String>, String>;

    /// Has the user choose a place for the file. Returns false if they cancel.
    fn save(&self, name: &str, contents: &str) -> Result<bool, String>;

    /// Ends this app.
    fn quit(&self);
}

/// What the web view gets for an address.
pub struct PageAnswer {
    pub content_type: &'static str,
    pub body: String,
}

pub struct Pages<D> {
    profiles: Profiles,
    desktop: D,
    /// The blocklist that someone looks at, until they save it.
    draft: RefCell<Option<Draft>>,
    loading: RefCell<Option<Loading>>,
    for_ai: RefCell<Option<for_ai::Draft>>,
    /// The connections of the days that someone looks at, with lines for each day or without.
    lines: RefCell<Option<Past<bool, Lines>>>,
    rule_uses: RefCell<Option<Past<Rules, RuleUses>>>,
    /// Whom the apps have contacted in the last 30 days.
    tallies: RefCell<Option<Past<(), Tallies>>>,
    warnings: RefCell<Known>,
    /// The last change that someone wanted, and what the present call is about.
    asked: RefCell<Option<Asked>>,
    control: RefCell<Control>,
    /// What someone has answered since the present call began.
    answered: Cell<Option<bool>>,
}

/// The simple mode has these pages too. Everything else is a single one there.
const IN_BOTH_MODES: [&str; 6] = ["about", "report", "schedule", "settings", "warning", "why"];

enum Page {
    /// Without a name, the profile in use.
    Profile(Option<ProfileName>),
    New,
    /// About having no profile.
    Off,
    Data,
    Connections,
    /// What someone may copy, which stays as it is until then.
    ForAi,
    /// Whom the apps have contacted.
    Privacy,
    /// One that is worth a look, or all of them.
    Warning,
    /// Why Doorman has blocked something.
    Why,
    /// With a note about what was done.
    Blocklists(Option<&'static str>),
    /// The blocklist in the draft.
    List,
    Streaming,
    Schedule,
    Terminal,
    /// With a note about what was done.
    Settings(Option<&'static str>),
    About,
    Report,
    Rules(ProfileName),
}

impl<D: Desktop> Pages<D> {
    pub fn new(profiles: Profiles, desktop: D) -> Self {
        let (draft, loading, tallies) = (RefCell::default(), RefCell::default(), RefCell::default());
        let (lines, rule_uses, warnings) = (RefCell::default(), RefCell::default(), RefCell::default());
        let (for_ai, asked, control) = (RefCell::default(), RefCell::default(), RefCell::new(Control::Other));
        let answered = Cell::default();
        Self {
            profiles,
            desktop,
            draft,
            loading,
            for_ai,
            lines,
            rule_uses,
            tallies,
            warnings,
            asked,
            control,
            answered,
        }
    }

    /// Makes the change that the address asks for, and returns the page to show next. `SCRIPT_NAME` and `MODE` are the
    /// addresses that are no pages.
    pub fn open(&self, address: &str) -> PageAnswer {
        if address.ends_with(SCRIPT_NAME) {
            return PageAnswer { content_type: "text/javascript", body: for_this_system(SCRIPT).into_owned() };
        }
        if address.ends_with(MODE) {
            return PageAnswer { content_type: "text/plain", body: self.settings().mode.to_string() };
        }
        if address.ends_with(ASKING) {
            let answer = if self.is_asking() { "yes" } else { "no" };
            return PageAnswer { content_type: "text/plain", body: answer.to_string() };
        }
        PageAnswer { content_type: "text/html", body: self.page(address).into_string() }
    }

    /// The last change that someone wanted, as long as that is new.
    fn asked(&self) -> Option<Asked> {
        self.asked.borrow().clone().filter(Asked::is_new)
    }

    /// Whether macOS shows a question. The app goes on meanwhile, and its pages load again.
    fn is_asking(&self) -> bool {
        self.asked.borrow().as_ref().is_some_and(|asked| asked.answer == Answer::Waiting)
    }

    /// Has macOS ask someone, and says whether they have approved the change.
    fn ask(&self, command: &[String]) -> Result<bool, String> {
        self.wait_for(|| self.desktop.change(command))
    }

    /// There are never two questions at once.
    fn wait_for(&self, question: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
        if self.is_asking() {
            return Err(format!("Answer the question that {OS} shows first."));
        }
        let about = self.control.borrow().clone();
        let remember = |answer: Option<Answer>| {
            self.asked.replace(answer.map(|answer| Asked { about: about.clone(), answer }));
        };
        remember(Some(Answer::Waiting));
        let result = question();
        let now = Instant::now();
        remember(result.as_ref().ok().map(|yes| if *yes { Answer::Approved(now) } else { Answer::Cancelled(now) }));
        self.answered.set(result.as_ref().ok().copied());
        if result == Ok(true) {
            self.warnings.replace(Known::Soon); // it can have settled one
        }
        result
    }

    fn page(&self, address: &str) -> Html {
        let query = Query::of(address);
        if !self.is_asking() {
            self.control.replace(Control::of(&query));
            self.answered.take();
        }
        let changed = self.change_view(&query);
        let (mode, is_menu) = (self.settings().mode, query.has("menu"));
        if is_menu || (mode == Mode::Simple && !IN_BOTH_MODES.iter().any(|page| query.has(page))) {
            let problem = changed.and_then(|()| self.change_at_once(&query)).err();
            let content = match (is_menu, mode) {
                (true, Mode::Advanced) => self.overview(|overview| overview.menu(problem.as_deref())),
                (true, Mode::Simple) => self.overview(|overview| Simple::new(overview, is_menu, problem).menu()),
                (false, _) => self.simple_window(&query, problem),
            };
            let again = match () {
                () if is_menu => "?menu".to_string(),
                () if query.has("limit") => page_address(query.part(&["limit", "amount", "time"])),
                () if query.has("review") => page_address(query.part(&["review", "app", "to"])),
                () => "?".to_string(),
            };
            return document(content, Some(again), mode, is_menu, None);
        }
        let (page, problem) = match changed.and_then(|()| self.change(&query)) {
            Ok(page) => (page, None),
            Err(problem) if query.has("for-ai") => (Page::ForAi, Some(problem)),
            Err(problem) if query.has("privacy") => (Page::Privacy, Some(problem)),
            Err(problem) if query.has("warning") => (Page::Warning, Some(problem)),
            Err(problem) if query.has("why") => (Page::Why, Some(problem)),
            Err(problem) if query.has("streaming") => (Page::Streaming, Some(problem)),
            Err(problem) if query.has("schedule") => (Page::Schedule, Some(problem)),
            Err(problem) if query.has("terminal") => (Page::Terminal, Some(problem)),
            Err(problem) if query.has("add") => (Page::New, Some(problem)),
            Err(problem) if query.has("off") => (Page::Off, Some(problem)),
            Err(problem) if query.has("settings") => (Page::Settings(None), Some(problem)),
            Err(problem) if query.has("save") => (Page::List, Some(problem)),
            Err(problem) if query.has("blocklists") => (Page::Blocklists(None), Some(problem)),
            Err(problem) if query.has("rules") => {
                (query.get("profile").map_or(Page::Profile(None), Page::Rules), Some(problem))
            }
            Err(problem) => (Page::Profile(query.get("profile")), Some(problem)),
        };
        let is_approved = self.answered.take();
        if is_approved.is_some() {
            self.asked.take(); // this page says it, and no other one
        }
        let mode = self.settings().mode; // someone can have loaded another one
        let again = self.again(&page, &query);
        let content = match page {
            Page::Profile(None) if self.profiles.is_off() => self.off_page(problem),
            Page::Profile(name) => self.profile_page(name, &query, problem),
            Page::New => self.new_page(&query, problem),
            Page::Off => self.off_page(problem),
            Page::Data => self.data_page(query.text("data").unwrap_or_default()),
            Page::Connections => {
                let selection = Selection::of(&query, self.settings().speed_unit);
                self.connections_page(&selection, query.text("do") == Some("save"))
            }
            Page::ForAi => self.for_ai_page(&query, problem),
            Page::Privacy => self.privacy_page(&query, problem),
            Page::Warning => self.warning_page(&query, mode, problem),
            Page::Why => self.why_page(&query, mode, problem),
            Page::Blocklists(note) => self.blocklists_page(&query, note, problem),
            Page::List => self.list_page(&query, problem),
            Page::Streaming => self.streaming_page(&query, problem),
            Page::Schedule => self.schedule_page(&query, mode, problem),
            Page::Terminal => self.terminal_page(&query, problem),
            Page::Settings(note) => self.settings_page(&query, note, mode, problem),
            Page::About => self.about_page(mode),
            Page::Report => self.report_page(&query, mode),
            Page::Rules(profile) => self.rules_page(&profile, problem),
        };
        document(content, again, mode, is_menu, is_approved)
    }

    /// The address that loads a page again, so that it follows what happens elsewhere. It repeats no change. None for what
    /// nothing else changes, such as the draft of a list or the connections of last week.
    fn again(&self, page: &Page, query: &Query) -> Option<String> {
        let profile = |name: &ProfileName, keys: &[&str]| {
            let name = name.to_string();
            page_address([("profile", name.as_str())].into_iter().chain(query.part(keys)))
        };
        Some(match page {
            Page::Profile(None) => "?".to_string(),
            // The query can say which app to show, and suggest what to fill in.
            Page::Profile(Some(name)) if query.has("suggest") => profile(name, &["app", "suggest", "to"]),
            Page::Profile(Some(name)) => profile(name, &["app", "limit"]),
            Page::Rules(name) => profile(name, &["rules"]),
            Page::New => "?new".to_string(),
            Page::Off => "?off".to_string(),
            Page::Data => format!("?data={}", query.text("data").unwrap_or_default()),
            Page::Connections => {
                let selection = Selection::of(query, self.settings().speed_unit);
                let today = self.desktop.now().day;
                return selection.days.range(today).contains(&today).then(|| selection.address(None));
            }
            Page::Blocklists(_) => "?blocklists".to_string(),
            // The whole log takes a while, and nothing on the page changes by itself.
            Page::ForAi | Page::List | Page::Privacy | Page::Warning | Page::Why | Page::About | Page::Report => {
                return None;
            }
            Page::Streaming => "?streaming".to_string(),
            Page::Schedule if query.has("preview") => {
                let days = DAYS.map(|(day, _)| day);
                page_address(
                    query.part(&[&["schedule", "once", "preview", "profile"], &days[..], &["from", "to"]].concat()),
                )
            }
            Page::Schedule if query.has("once") => "?schedule&once".to_string(),
            Page::Schedule => "?schedule".to_string(),
            Page::Terminal => "?terminal".to_string(),
            Page::Settings(_) if self.loading.borrow().is_some() => return None,
            Page::Settings(_) if asks_to_keep_all(query) => "?settings&keep-log=forever".to_string(),
            Page::Settings(_) => "?settings".to_string(),
        })
    }

    /// Only about what this user sees, on every page of both modes.
    fn change_view(&self, query: &Query) -> Result<(), String> {
        let dismissed = Dismissed::new(self.desktop.folder());
        if let Some(mode) = query.text("mode") {
            self.change_setting("mode", mode)?;
        }
        if let Some(key) = query.text("dismiss") {
            dismissed.add(key).map_err(|error| error.to_string())?;
        }
        if let Some(key) = query.text("restore") {
            dismissed.remove(key).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Without a change to make, this only says which page the address is for.
    fn change(&self, query: &Query) -> Result<Page, String> {
        self.quit_or_start(query)?;
        if query.has("new") {
            return Ok(Page::New);
        }
        if query.has("off") {
            if query.has("use") {
                self.request(&[&"off"])?;
            }
            return Ok(Page::Off);
        }
        if query.has("data") {
            if query.has("reset") {
                self.desktop.begin_session();
            }
            return Ok(Page::Data);
        }
        if query.has("connections") {
            if query.text("do") != Some("preview") {
                return Ok(Page::Connections);
            }
            return self.draft_connections(query).map(|()| Page::ForAi).map_err(|error| error.to_string());
        }
        if query.has("for-ai") {
            return self.copy_for_ai(query).map(|()| Page::ForAi);
        }
        if query.has("privacy") {
            return self.change_contact(query).map(|()| Page::Privacy);
        }
        if query.has("warning") {
            return self.change_warning(query).map(|()| Page::Warning);
        }
        if query.has("why") {
            return self.change_why(query).map(|()| Page::Why);
        }
        if query.has("blocklists") {
            return self.change_blocklists(query);
        }
        if query.has("about") {
            return Ok(Page::About);
        }
        if query.has("report") {
            return Ok(Page::Report);
        }
        if query.has("streaming") {
            return self.change_streaming_sites(query).map(|()| Page::Streaming);
        }
        if query.has("schedule") {
            return self.change_schedule(query).map(|()| Page::Schedule);
        }
        if query.has("terminal") {
            if let Some(prompt) = terminal::prompt(query).filter(|_| query.has("with-data")) {
                return self.draft_question(&prompt).map(|()| Page::ForAi);
            }
            return self.change_scope(query).map(|()| Page::Terminal);
        }
        if query.has("settings") {
            for name in ["theme", "speeds", "menu-data", "warnings"] {
                query.text(name).map_or(Ok(()), |value| self.change_setting(name, value))?;
            }
            if let Some(choice) = query.get("keep-log").filter(|_| !asks_to_keep_all(query)) {
                self.limit_log(choice)?;
            }
            if let Some(on_or_off) = query.text("strict") {
                self.request(&[&"strict", &on_or_off])?;
            }
            if query.has("uninstall") {
                self.uninstall(query.has("everything"))?;
            }
            let note = query.get("reset").map_or(Ok(None), |what| self.reset(what))?;
            return Ok(Page::Settings(note.or(self.change_state(query)?)));
        }
        if query.has("add") {
            return self.add_profile(query).map(|name| Page::Profile(Some(name)));
        }
        let Some(profile) = query.get::<ProfileName>("profile") else { return Ok(Page::Profile(None)) };
        if query.has("suggest") {
            return Ok(Page::Profile(Some(profile)));
        }
        if query.has("use") {
            self.request(&[&"profile", &profile])?;
        } else if query.has("remove") {
            self.request(&[&"remove-profile", &profile])?;
            return Ok(Page::Profile(None));
        } else if let Some(kind) = query.get::<Kind>("kind") {
            self.request(&[&"kind", &profile, &kind])?;
        } else if query.has("slow") {
            let streaming = self.streaming_sites().list().map_err(|error| error.to_string())?;
            self.change_rules(&profile, speed::command(query, self.settings().speed_unit, &streaming)?)?;
        } else if query.has("fast") && query.text("to") == Some("streaming") {
            self.change_rules(&profile, speed::for_streaming(None))?;
        } else if let (true, Some(app), Some(to)) = (query.has("fast"), query.get::<App>("app"), query.text("to")) {
            let places = to.split(' ').map(str::to_string);
            self.change_rules(&profile, [words(&[&"slow", &app]), places.collect(), words(&[&"never"])].concat())?;
        } else if query.has("pause") {
            self.change_rules(&profile, pause::command(query)?)?;
        } else if let (true, Some(app), Some(to)) = (query.has("unpause"), query.get::<App>("app"), query.text("to")) {
            self.change_rules(&profile, words(&[&"pause", &app, &to, &"never"]))?;
        } else if query.has("amount") {
            self.request_all(&[limit::command(&profile, query)?])?;
        } else if let Some(part) = query.get("unlimit") {
            self.request_all(&[limit::removal(&profile, &part)])?;
        } else if let (Some(network), Some(router)) = (query.text("network"), query.get::<Router>("router")) {
            self.request(&[&"add-network", &profile, &network, &router])?;
        } else if let Some(network) = query.text("unnetwork") {
            self.request(&[&"remove-network", &profile, &network])?;
        } else if query.has("pick") {
            if let Some(app) = self.desktop.choose_app() {
                self.put_on_list(&profile, &App::At(app))?;
            }
        } else if let (Some(app), Some(destination)) = (query.get("app"), query.get("to")) {
            match query.get("set") {
                Some(action) if query.has("hour") => {
                    let until = Some(End::At(self.desktop.now().in_an_hour()));
                    self.change_rules(&profile, Rule { action, app, destination, until }.words())?;
                }
                action => self.set(&profile, &app, &destination, action)?,
            }
        } else if let Some(rule) = query.get::<Rule>("unrule") {
            self.change_rules(&profile, [words(&[&"remove"]), rule.words()].concat())?;
        }
        Ok(if query.has("rules") { Page::Rules(profile) } else { Page::Profile(Some(profile)) })
    }

    /// Closes Doorman completely, or starts its firewall after that.
    fn quit_or_start(&self, query: &Query) -> Result<(), String> {
        if query.has("start") {
            self.wait_for(|| self.desktop.start().map(|()| true))?;
        }
        if query.has("quit") && self.ask(&words(&[&"quit"]))? {
            self.desktop.quit();
        }
        Ok(())
    }

    /// Removes Doorman from this Mac, and this app with it.
    fn uninstall(&self, everything: bool) -> Result<(), String> {
        let command = if everything { words(&[&"uninstall", &"everything"]) } else { words(&[&"uninstall"]) };
        if self.ask(&command)? {
            self.desktop.quit();
        }
        Ok(())
    }

    /// Allows or blocks an app's connections to a destination, or has Doorman ask about them again. A rule is
    /// only there if it makes a difference.
    fn set(&self, profile: &ProfileName, app: &App, to: &Destination, wanted: Option<Action>) -> Result<(), String> {
        self.setting(profile, app, to, wanted)?.map_or(Ok(()), |words| self.change_rules(profile, words))
    }

    /// The command that does what `set` promises. None if nothing has to change.
    fn setting(
        &self,
        profile: &ProfileName,
        app: &App,
        to: &Destination,
        wanted: Option<Action>,
    ) -> Result<Option<Vec<String>>, String> {
        let rules = self.rules(profile).map_err(|error| error.to_string())?;
        let mut others = rules.clone();
        others.remove(app, to);
        let listed = self.listed([(app, to)]);
        let needed = wanted.filter(|_| state(&others, &listed, app, to) != wanted);
        Ok(match needed {
            _ if needed == rules.find(app, to).map(|rule| rule.action) => None,
            Some(action) => Some(words(&[&action, app, to])),
            None => Some(words(&[&"remove", app, to])),
        })
    }

    /// The list holds the apps that differ from the rest.
    fn put_on_list(&self, profile: &ProfileName, app: &App) -> Result<(), String> {
        let mut others = self.rules(profile).map_err(|error| error.to_string())?;
        others.remove(app, &EVERYTHING);
        self.set(profile, app, &EVERYTHING, Some(opposite(state(&others, &Listed::default(), app, &EVERYTHING))))
    }

    /// Changes the rules of a profile, given the words of a command for them.
    fn change_rules(&self, profile: &ProfileName, command: Vec<String>) -> Result<(), String> {
        let is_in_use = self.profiles.current().is_ok_and(|current| current == *profile);
        let start = if is_in_use { Vec::new() } else { words(&[&"--profile", profile]) };
        self.request_all(&[[start, command].concat()])
    }

    fn request(&self, parts: &[&dyn Display]) -> Result<(), String> {
        self.request_all(&[words(parts)])
    }

    /// Someone approves all of these commands at once. If they don't, the page just shows that nothing has changed.
    fn request_all(&self, commands: &[Vec<String>]) -> Result<(), String> {
        match commands {
            [] => return Ok(()),
            [command] => self.ask(command),
            commands => {
                let steps = commands.iter().map(command_line::join);
                self.ask(&["do".to_string()].into_iter().chain(steps).collect::<Vec<_>>())
            }
        }
        .map(drop)
    }

    fn rules(&self, profile: &ProfileName) -> io::Result<Rules> {
        self.profiles.rules(profile)?.load()
    }

    fn off_page(&self, problem: Option<String>) -> io::Result<Html> {
        let (profiles, last) = (self.profiles.list()?, self.profiles.current()?);
        let last = profiles.iter().find(|profile| profile.name == last);
        let is_off = self.profiles.is_off();
        let (timetable, now) = (self.timetable(&profiles)?, self.desktop.now());
        let until = timetable.next_change(now).map(|change| match timetable.at(change) {
            Some(Choice::Profile(name)) => format!("{}, when it is time for {name}", change.brief(now)),
            _ => change.brief_end(now),
        });
        Ok(html! {
            (navigation(&profiles, &Page::Off))
            main {
                header {
                    h1 { "Off" }
                    @match last.filter(|_| is_off) {
                        Some(last) => { a.button href=(last.link(&[("use", "")])) { "Use " (last.name) " again" } }
                        None => { a.button href="?off&use" { "Turn Doorman off" } }
                    }
                }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if is_off { (Off::NoProfile.note(&timetable, now, false)) }
                p { "Every app can connect then. Doorman blocks nothing, limits nothing and counts no data." }
                p { (until.map_or("It stays off until you choose a profile again.".to_string(), |until| {
                    format!("It stays off until {until}, or until you choose a profile again.")
                })) }
                @if profiles.iter().any(|profile| !profile.networks.is_empty()) {
                    p { "On the networks of a profile, Doorman turns itself on." }
                }
                p { "You can also have it off at set times, such as every evening. Choose them in the " a.quiet href="?schedule" { "schedule" } "." }
                h2.section { "Quit" }
                p { (for_this_system("This also removes the door from the menu bar. Open Doorman or restart this Mac to get it back.")) }
                div.buttons { (quit_link(false, "Quit Doorman…")) }
                p { "To remove Doorman from your " (PC) ", go to " a.quiet href="?settings" { "Settings" } "." }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    fn timetable(&self, profiles: &[Profile]) -> io::Result<Timetable> {
        Ok(Timetable::new(profiles, &self.profiles.off_times()?))
    }

    /// What blocklists have against connections of these apps to these destinations.
    fn listed<'a>(&self, places: impl IntoIterator<Item = (&'a App, &'a Destination)>) -> Listed {
        let connections: HashSet<Connection> = places.into_iter().filter_map(|(app, to)| example(app, to)).collect();
        let connections = Vec::from_iter(connections);
        let listed = if connections.is_empty() { Vec::new() } else { self.desktop.listed(&connections) };
        connections.into_iter().zip(listed).filter_map(|(connection, subject)| Some((connection, subject?))).collect()
    }
}

fn document(
    content: io::Result<Html>,
    again: Option<String>,
    mode: Mode,
    is_menu: bool,
    is_approved: Option<bool>,
) -> Html {
    let content = content.unwrap_or_else(|error| {
        html! { main { (problem_note(&error.to_string())) (mode_switch(mode, is_menu)) } }
    });
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                title { "Doorman" }
                meta http-equiv="Content-Security-Policy"
                    content="default-src 'none'; script-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; form-action 'self'";
                style { (STYLE) }
                script defer src=(SCRIPT_NAME) {}
            }
            body data-mode=[(!is_menu).then_some(mode)] data-live=[again] {
                (content) @if is_menu { (pin()) }
                (said(is_approved))
            }
        }
    }
}

/// Keeps the menu open, in a window of its own. The app does that.
fn pin() -> Html {
    html! {
        a.pin href="pin" role="button" aria-pressed="false" aria-label="Pin" title="Keep the menu open" {
            svg viewBox="0 0 16 16" width="16" height="16" { path d="M5.5 2h5M6.5 2v4.5L4.5 9h7l-2-2.5V2M8 9v5" {} }
        }
    }
}

const SCRIPT_NAME: &str = "pages.js";
/// Says only which mode is in use, so that an open window can ask for it all the time.
const MODE: &str = "/mode";
/// Says whether macOS shows a question right now.
const ASKING: &str = "/asking";
const SCRIPT: &str = include_str!("pages.js");
const STYLE: Html = Html::from_already_escaped_const(include_str!("pages.css"));
/// As in a schedule, and as on the page.
const DAYS: [(&str, &str); 7] =
    [("mon", "Mon"), ("tue", "Tue"), ("wed", "Wed"), ("thu", "Thu"), ("fri", "Fri"), ("sat", "Sat"), ("sun", "Sun")];
const EVERYTHING: Destination = Destination::EVERYTHING;

/// Why Doorman does nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Off {
    /// It has quit, or is about to start.
    NoFirewall,
    NoProfile,
}

impl Off {
    /// With what turns it on, unless that is on the page anyway.
    fn note(self, timetable: &Timetable, now: Moment, is_menu: bool) -> Html {
        let address = if is_menu { "?menu&start" } else { "?start" };
        let until = timetable.next_change(now).map(|change| format!(" until {}", change.brief_end(now)));
        html! {
            @match self {
                Self::NoFirewall => {
                    (problem_note(without_firewall()))
                    div.buttons { a.button href=(address) { "Start Doorman…" } }
                }
                Self::NoProfile => {
                    (problem_note(&format!(
                        "Doorman is off{}, so every app can connect. Choose a profile to turn it on.",
                        until.unwrap_or_default()
                    )))
                }
            }
        }
    }
}

/// While something keeps Doorman from some of its work.
fn protection_note(protection: &Protection) -> Html {
    html! {
        @if *protection != Protection::Everything {
            p.problem role="alert" { strong { (protection.title()) } " " (protection.text()) }
        }
    }
}

impl<D: Desktop> Pages<D> {
    /// Only people themselves may move an icon of Windows 11 next to the clock.
    fn icon_note(&self) -> Html {
        const KEY: &str = "hidden-icon";
        let is_wanted = self.desktop.hides_icon() && !Dismissed::new(self.desktop.folder()).has(KEY);
        html! {
            @if is_wanted {
                p.note {
                    strong { "Windows hides Doorman’s door." } " Next to the clock, it shows you all the time whether Doorman is on. "
                    "In the settings, open “Other system tray icons” and turn Doorman on. "
                    a.quiet href=(web_link(TASKBAR_SETTINGS)) { "Open the settings" } " "
                    a.quiet href={ "?dismiss=" (KEY) } { "Leave it there" }
                }
            }
        }
    }
}

fn quit_link(is_menu: bool, title: &str) -> Html {
    html! { a.button[!is_menu] aria-label="Quit Doorman…" href=(if is_menu { "?menu&quit" } else { "?off&quit" }) { (title) } }
}
const KINDS: [Kind; 3] = [Kind::BlockList, Kind::AllowList, Kind::Ask];

/// What the rule for everything says in a profile of this kind.
fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::BlockList => "Block list",
        Kind::AllowList => "Allow list",
        Kind::Ask => "Ask",
    }
}

fn explanation(kind: Kind) -> &'static str {
    match kind {
        Kind::BlockList => "Every app may connect, except the ones you switch off. Good for every day.",
        Kind::AllowList => "No app may connect, except the ones you switch on. Good for mobile data and hotspots.",
        Kind::Ask => "Doorman asks you about each new app. Good for finding out what your apps do.",
    }
}

/// Arguments for the `doorman` command.
fn words(parts: &[&dyn Display]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

fn brief(end: End, now: Moment) -> String {
    let moment = match end {
        End::At(moment) => moment,
        End::Quit => return "it quits".to_string(),
        End::Restart => return format!("the {PC} restarts"),
    };
    moment.brief(now)
}

/// What blocklists have against connections.
type Listed = HashMap<Connection, Subject>;

fn opposite(state: Option<Action>) -> Action {
    if state == Some(Action::Allow) { Action::Block } else { Action::Allow }
}

/// What Doorman does with an app's connections to a destination. None if it asks.
fn state(rules: &Rules, listed: &Listed, app: &App, to: &Destination) -> Option<Action> {
    rules.find(app, to).map(|rule| rule.action).or_else(|| decide(rules, listed, &example(app, to)?))
}

fn decide(rules: &Rules, listed: &Listed, connection: &Connection) -> Option<Action> {
    match listed.get(connection) {
        Some(subject) => Some(rules.decide_listed(connection, *subject)),
        None => rules.decide(connection),
    }
}

/// Stands for all connections of an app to a destination.
fn example(app: &App, to: &Destination) -> Option<Connection> {
    let App::At(app) = app else { return None };
    let (host, address) = match &to.host {
        Host::Any | Host::Calls => (None, None),
        Host::Site(site) => (Some(site.home.clone()), None),
        Host::Name(name) | Host::Domain(name) => (Some(name.clone()), None),
        Host::Pattern(pattern) => (pattern.as_str().replace('*', "0").parse().ok(), None),
        Host::Range(range) => (None, Some(range.start())),
        Host::Address(address) => (None, Some(*address)),
    };
    let address = SocketAddr::new(address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED)), to.port.unwrap_or_default());
    Some(Connection { app: app.clone(), host, address, is_call: to.host == Host::Calls })
}

impl Profile {
    /// The address of its page, with a change to make first.
    fn link(&self, change: &[(&str, &str)]) -> String {
        format!(
            "?{}",
            Serializer::new(String::new()).append_pair("profile", &self.name.to_string()).extend_pairs(change).finish()
        )
    }
}

/// A switch for what is on or off. What Doorman would ask about is neither, so that has a list instead. Someone can decide
/// there before it asks.
fn decision(state: Option<Action>, label: &str, place: &[(&str, &str)]) -> Html {
    let Some(action) = state else {
        return html! {
            form.at-once.decision {
                @for (key, value) in place { input type="hidden" name=(key) value=(value); }
                select name="set" aria-label=(label) {
                    option value="" selected { "Ask" }
                    option value=(Action::Allow) { "Allow" }
                    option value=(Action::Block) { "Block" }
                }
            }
        };
    };
    let set = opposite(state).to_string();
    let address = page_address(place.iter().copied().chain([("set", set.as_str())]));
    html! { a.switch role="checkbox" aria-checked=(action == Action::Allow) aria-label=(label) href=(address) {} }
}

/// The switch between the two modes, which every page has.
fn mode_switch(mode: Mode, is_menu: bool) -> Html {
    html! {
        div.mode.kinds role="radiogroup" aria-label="Mode" {
            @for (choice, title) in [(Mode::Simple, "Simple"), (Mode::Advanced, "Advanced")] {
                a role="radio" aria-checked=(choice == mode) href={ "?" @if is_menu { "menu&" } "mode=" (choice) } { (title) }
            }
        }
    }
}

fn navigation(profiles: &[Profile], page: &Page) -> Html {
    let shown = if let Page::Profile(name) = page { name.as_ref() } else { None };
    html! {
        nav {
            a aria-current=[matches!(page, Page::Data).then_some("page")] href="?data" { "Data use" }
            a aria-current=[matches!(page, Page::Connections).then_some("page")] href="?connections" { "Connections" }
            a aria-current=[matches!(page, Page::Privacy).then_some("page")] href="?privacy" { "Privacy" }
            a aria-current=[matches!(page, Page::Blocklists(_) | Page::List).then_some("page")] href="?blocklists" { "Blocklists" }
            a aria-current=[matches!(page, Page::Streaming).then_some("page")] href="?streaming" { "Streaming sites" }
            a aria-current=[matches!(page, Page::Schedule).then_some("page")] href="?schedule" { "Schedule" }
            a aria-current=[matches!(page, Page::Terminal).then_some("page")] href="?terminal" { "Terminal and AI" }
            a aria-current=[matches!(page, Page::Settings(_)).then_some("page")] href="?settings" { "Settings" }
            a aria-current=[matches!(page, Page::About | Page::Report).then_some("page")] href="?about" { "About" }
            h2 { "Profiles" }
            @for profile in profiles {
                a.in-use[profile.is_in_use] aria-current=[(shown == Some(&profile.name)).then_some("page")] href=(profile.link(&[])) {
                    (profile.name)
                }
            }
            a.off.in-use[!profiles.iter().any(|profile| profile.is_in_use)] aria-current=[matches!(page, Page::Off).then_some("page")] href="?off" { "Off" }
            a.quiet href="?new" { "New profile" }
        }
    }
}

/// None of the profiles is in use while Doorman is off.
fn in_use(profiles: &[Profile]) -> Choice {
    let profile = profiles.iter().find(|profile| profile.is_in_use);
    profile.map_or(Choice::Off, |profile| Choice::Profile(profile.name.clone()))
}

fn percent(part: u64, whole: u64) -> u64 {
    (part as f64 / whole as f64 * 100.0).round() as u64
}

/// What someone has typed as a site: its name, its web address, or nothing for all of them.
fn address_of(text: &str) -> Result<Destination, String> {
    let host = match text.trim() {
        "" | "*" => Host::Any,
        site => typed_site(site).map_err(|_| wrong_address(site, "a site such as example.com"))?,
    };
    Ok(Destination { host, port: None })
}

/// What people call a destination.
fn place_name(destination: &Destination) -> String {
    if *destination == EVERYTHING { "any site".to_string() } else { destination.label() }
}

/// The choices of a pop-up menu for an app. The chosen one is there too if Doorman hasn't seen it lately.
fn app_options(apps: &[&App], chosen: Option<&App>) -> Html {
    let missing = chosen.filter(|chosen| !apps.contains(chosen));
    html! {
        @for app in missing.iter().chain(apps) { option value=(app) selected[chosen == Some(*app)] { (app.name()) } }
    }
}

fn problem_note(problem: &str) -> Html {
    html! { p.problem role="alert" { (problem) } }
}

/// The part of an address behind the question mark. What follows a `#` is only for the web view.
struct Query(HashMap<String, String>);

impl Query {
    fn of(address: &str) -> Self {
        let address = address.split_once('#').map_or(address, |(address, _)| address);
        let query = address.split_once('?').map_or("", |(_, query)| query);
        Self(form_urlencoded::parse(query.as_bytes()).into_owned().collect())
    }

    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn get<T: FromStr>(&self, key: &str) -> Option<T> {
        self.text(key)?.parse().ok()
    }

    /// Only what it says about these.
    fn part<'a>(&'a self, keys: &[&'a str]) -> impl Iterator<Item = (&'a str, &'a str)> {
        keys.iter().filter_map(|key| Some((*key, self.text(key)?))).collect::<Vec<_>>().into_iter()
    }
}

/// Of a page, with what it should show or change first.
fn page_address<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    format!("?{}", Serializer::new(String::new()).extend_pairs(pairs).finish())
}
