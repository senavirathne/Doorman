//! The pages of Doorman's window, and of the menu below its icon. Each mode has a design of its own.
//!
//! The window works like a web browser. Each click opens an address, which may ask for a change, and the
//! answer is the page to show next.

mod at_once;
mod blocklists;
mod browse;
mod connections;
mod data;
mod limit;
mod map;
mod menu;
mod overview;
mod pause;
mod profile;
mod rules;
mod settings;
mod simple;
mod speed;
mod streaming;
mod table;
mod terminal;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

use form_urlencoded::Serializer;
use maud::{DOCTYPE, Html, html};

use self::blocklists::Draft;
use self::connections::Selection;
use self::simple::Simple;
use crate::{
    Action, Activity, App, AppPath, BlocklistStatus, Connection, Countries, DayUse, Destination, End, Host, Kind,
    LoggedConnection, Mode, Moment, Profile, ProfileName, Profiles, Router, Rule, Rules, Subject, typed_site,
};

/// What the window needs from the Mac.
pub trait Desktop {
    /// None if the firewall is off.
    fn activity(&self) -> Option<Activity>;

    /// Runs the `doorman` command. The purpose is for whoever enters the password, and an error for the user.
    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String>;

    /// Changes what the simple mode and the menu can change, without a password.
    fn change(&self, words: &[String]) -> Result<(), String>;

    /// Has the user pick an app. None if they cancel.
    fn choose_app(&self) -> Option<AppPath>;

    /// The apps' data on each of the last days, today included. None if the firewall is off.
    fn data_history(&self, days: u16) -> Option<Vec<DayUse>>;

    fn now(&self) -> Moment;

    /// What the firewall has of the blocklists in use. None if it is off.
    fn blocklists(&self) -> Vec<BlocklistStatus>;

    /// Has the firewall look for new versions of the blocklists now.
    fn update_blocklists(&self);

    /// What the entries of blocklists are about that cover each of these connections.
    fn listed(&self, connections: &[Connection]) -> Vec<Option<Subject>>;

    /// Those that connect this Mac to the internet. None if the firewall is off.
    fn routers(&self) -> Vec<Router>;

    /// Tells where addresses are.
    fn countries(&self) -> &Countries;

    /// The log of the last days, today included. None if the firewall is off.
    fn connections(&self, days: u16) -> Option<Vec<LoggedConnection>>;

    /// The bytes of that log. None if the firewall is off.
    fn log_size(&self) -> Option<u64>;

    /// Puts the text on the clipboard.
    fn copy(&self, text: &str);

    /// The text on the clipboard.
    fn paste(&self) -> Option<String>;

    /// Has the user pick a text file, and returns its text. None if they cancel.
    fn open_file(&self) -> Result<Option<String>, String>;

    /// Where Doorman keeps files for this user.
    fn folder(&self) -> PathBuf;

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
}

enum Page {
    /// Without a name, the profile in use.
    Profile(Option<ProfileName>),
    New,
    /// About having no profile.
    Off,
    Data,
    Connections,
    /// With a note about what was done.
    Blocklists(Option<&'static str>),
    /// The blocklist in the draft.
    List,
    Streaming,
    Terminal,
    Settings,
    Rules(ProfileName),
}

impl<D: Desktop> Pages<D> {
    pub fn new(profiles: Profiles, desktop: D) -> Self {
        Self { profiles, desktop, draft: RefCell::default() }
    }

    /// Makes the change that the address asks for, and returns the page to show next. `SCRIPT_NAME` and `MODE` are the
    /// addresses that are no pages.
    pub fn open(&self, address: &str) -> PageAnswer {
        if address.ends_with(SCRIPT_NAME) {
            return PageAnswer { content_type: "text/javascript", body: SCRIPT.to_string() };
        }
        if address.ends_with(MODE) {
            return PageAnswer { content_type: "text/plain", body: self.settings().mode.to_string() };
        }
        PageAnswer { content_type: "text/html", body: self.page(address).into_string() }
    }

    fn page(&self, address: &str) -> Html {
        let query = Query::of(address);
        let changed = query.text("mode").map_or(Ok(()), |mode| self.change_setting("mode", mode));
        let (mode, is_menu) = (self.settings().mode, query.has("menu"));
        if is_menu || mode == Mode::Simple {
            let problem = changed.and_then(|()| self.change_at_once(&query)).err();
            let content = match (is_menu, mode) {
                (true, Mode::Advanced) => self.overview(|overview| overview.menu(problem.as_deref())),
                (true, Mode::Simple) => {
                    self.overview(|overview| Simple { overview, is_menu, clicked: None, problem }.menu())
                }
                (false, _) => self.simple_window(query.get("app"), problem),
            };
            return document(content, mode, is_menu);
        }
        let (page, problem) = match changed.and_then(|()| self.change(&query)) {
            Ok(page) => (page, None),
            Err(problem) if query.has("streaming") => (Page::Streaming, Some(problem)),
            Err(problem) if query.has("terminal") => (Page::Terminal, Some(problem)),
            Err(problem) if query.has("add") => (Page::New, Some(problem)),
            Err(problem) if query.has("off") => (Page::Off, Some(problem)),
            Err(problem) if query.has("settings") => (Page::Settings, Some(problem)),
            Err(problem) if query.has("save") => (Page::List, Some(problem)),
            Err(problem) if query.has("blocklists") => (Page::Blocklists(None), Some(problem)),
            Err(problem) if query.has("rules") => {
                (query.get("profile").map_or(Page::Profile(None), Page::Rules), Some(problem))
            }
            Err(problem) => (Page::Profile(query.get("profile")), Some(problem)),
        };
        let content = match page {
            Page::Profile(None) if self.profiles.is_off() => self.off_page(problem),
            Page::Profile(name) => self.profile_page(name, &query, problem),
            Page::New => self.new_page(problem),
            Page::Off => self.off_page(problem),
            Page::Data => self.data_page(query.text("data").unwrap_or_default()),
            Page::Connections => {
                self.connections_page(&Selection::of(&query, self.settings().speed_unit), query.text("do"))
            }
            Page::Blocklists(note) => self.blocklists_page(&query, note, problem),
            Page::List => self.list_page(&query, problem),
            Page::Streaming => self.streaming_page(&query, problem),
            Page::Terminal => self.terminal_page(&query, problem),
            Page::Settings => self.settings_page(problem),
            Page::Rules(profile) => self.rules_page(&profile, problem),
        };
        document(content, mode, is_menu)
    }

    /// Without a change to make, this only says which page the address is for.
    fn change(&self, query: &Query) -> Result<Page, String> {
        self.quit_or_start(query)?;
        if query.has("new") {
            return Ok(Page::New);
        }
        if query.has("off") {
            if query.has("use") {
                self.change_profiles("turn itself off, so that every app can connect", &[&"off"])?;
            }
            return Ok(Page::Off);
        }
        if query.has("data") {
            return Ok(Page::Data);
        }
        if query.has("connections") {
            return Ok(Page::Connections);
        }
        if query.has("blocklists") {
            return self.change_blocklists(query);
        }
        if query.has("streaming") {
            return self.change_streaming_sites(query).map(|()| Page::Streaming);
        }
        if query.has("terminal") {
            return self.change_scope(query).map(|()| Page::Terminal);
        }
        if query.has("settings") {
            for name in ["speeds", "menu-data"] {
                query.text(name).map_or(Ok(()), |value| self.change_setting(name, value))?;
            }
            query.text("keep-log").map_or(Ok(()), |limit| self.limit_log(limit))?;
            return Ok(Page::Settings);
        }
        if let Some(name) = query.text("add") {
            let name: ProfileName = name.parse().map_err(|_| format!("“{name}” can’t be the name of a profile."))?;
            let kind: Kind = query.get("kind").ok_or("Choose what kind of profile it is.")?;
            self.change_profiles(&format!("add the profile {name}"), &[&"add-profile", &name, &kind])?;
            return Ok(Page::Profile(Some(name)));
        }
        let Some(profile) = query.get::<ProfileName>("profile") else { return Ok(Page::Profile(None)) };
        if query.has("suggest") {
            return Ok(Page::Profile(Some(profile)));
        }
        if query.has("use") {
            self.change_profiles(&format!("use the profile {profile}"), &[&"profile", &profile])?;
        } else if query.has("remove") {
            self.change_profiles(&format!("remove the profile {profile}"), &[&"remove-profile", &profile])?;
            return Ok(Page::Profile(None));
        } else if let Some(kind) = query.get("kind") {
            let purpose = format!("make the profile {profile} this kind: {}", title(kind));
            self.change_profiles(&purpose, &[&"kind", &profile, &kind])?;
        } else if query.has("schedule") {
            let days = DAYS.map(|(key, _)| query.has(key).then_some(key)).into_iter().flatten().collect::<Vec<_>>();
            let hours = format!("{}-{}", query.text("from").unwrap_or_default(), query.text("to").unwrap_or_default());
            if days.is_empty() {
                return Err("Choose at least one day.".to_string());
            }
            let purpose = format!("use the profile {profile} by itself:\n{} {hours}", days.join(" "));
            let words = days.iter().map(|day| day as &dyn Display);
            let command: Vec<&dyn Display> = [&"schedule" as &dyn Display, &profile]
                .into_iter()
                .chain(words)
                .chain([&hours as &dyn Display])
                .collect();
            self.change_profiles(&purpose, &command)?;
        } else if query.has("unschedule") {
            let purpose = format!("no longer use the profile {profile} by itself");
            self.change_profiles(&purpose, &[&"schedule", &profile, &"never"])?;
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
            let (site, limit) = (address_of(query.text("site").unwrap_or_default())?, limit::command(query)?);
            let purpose = format!("limit {} to {}", limited(&profile, &site), limit.join(" "));
            let mut parts: Vec<&dyn Display> = vec![&"limit", &profile];
            parts.extend((site != EVERYTHING).then_some(&site as &dyn Display));
            parts.extend(limit.iter().map(|word| word as &dyn Display));
            self.change_profiles(&purpose, &parts)?;
        } else if let Some(site) = query.text("unlimit") {
            let site = address_of(site)?;
            let purpose = format!("remove the limit of {}", limited(&profile, &site));
            match site == EVERYTHING {
                true => self.change_profiles(&purpose, &[&"limit", &profile, &"none"])?,
                false => self.change_profiles(&purpose, &[&"limit", &profile, &site, &"none"])?,
            }
        } else if let (Some(network), Some(router)) = (query.text("network"), query.get::<Router>("router")) {
            let purpose = format!("use the profile {profile} on the network {network}");
            self.change_profiles(&purpose, &[&"add-network", &profile, &network, &router])?;
        } else if let Some(network) = query.text("unnetwork") {
            let purpose = format!("no longer use the profile {profile} on the network {network}");
            self.change_profiles(&purpose, &[&"remove-network", &profile, &network])?;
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

    /// Closes Doorman completely, or starts its firewall after that. macOS asks for the password first.
    fn quit_or_start(&self, query: &Query) -> Result<(), String> {
        if query.has("start") {
            self.change_profiles("start its firewall", &[&"start"])?;
        }
        if query.has("quit") {
            let purpose = "quit. Then every app can connect, until you open Doorman again or restart this Mac";
            self.change_profiles(purpose, &[&"quit"])?;
            // Unless someone has cancelled that.
            if self.desktop.activity().is_none() {
                self.desktop.quit();
            }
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

    fn change_rules(&self, profile: &ProfileName, words: Vec<String>) -> Result<(), String> {
        let file = self.profiles.rules(profile).map_err(|error| error.to_string())?;
        let purpose = format!("Doorman will change the profile {profile}:\n{}", words.join(" "));
        self.run(&purpose, &file.path().to_string_lossy(), &words)
    }

    fn change_profiles(&self, purpose: &str, parts: &[&dyn Display]) -> Result<(), String> {
        let words = words(parts);
        self.run(&format!("Doorman will {purpose}."), &self.profiles.file_in_use().to_string_lossy(), &words)
    }

    fn run(&self, purpose: &str, rules: &str, words: &[String]) -> Result<(), String> {
        let words = words.iter().map(String::as_str);
        let arguments: Vec<&str> = ["--rules", rules].into_iter().chain(words).collect();
        self.desktop.run_as_administrator(purpose, &arguments)
    }

    fn rules(&self, profile: &ProfileName) -> io::Result<Rules> {
        self.profiles.rules(profile)?.load()
    }

    fn new_page(&self, problem: Option<String>) -> io::Result<Html> {
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::New))
            main {
                h1 { "New profile" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                form {
                    label for="name" { "Name" }
                    input id="name" name="add" type="text" required maxlength="64" placeholder="Travel" autofocus;
                    @for kind in KINDS {
                        label.kind {
                            input type="radio" name="kind" value=(kind) checked[kind == Kind::AllowList];
                            span { strong { (title(kind)) } small { (explanation(kind)) } }
                        }
                    }
                    button.button { "Add profile" }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    fn off_page(&self, problem: Option<String>) -> io::Result<Html> {
        let (profiles, last) = (self.profiles.list()?, self.profiles.current()?);
        let last = profiles.iter().find(|profile| profile.name == last);
        let is_off = self.profiles.is_off();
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
                @if is_off { (Off::NoProfile.note(false)) }
                p { "Without a profile, Doorman does nothing. It doesn’t block, slow down or ask about any app. Data limits and blocklists don’t apply, and it counts no data." }
                p { "It stays off, also after this Mac restarts, until you choose a profile." }
                h2.section { "Quit" }
                p { "This closes Doorman completely, and its door leaves the menu bar. macOS asks for your password. Doorman is back when you open it from the Applications folder, or when this Mac restarts." }
                div.buttons { (quit_link(false, "Quit Doorman…")) }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// What blocklists have against connections of these apps to these destinations.
    fn listed<'a>(&self, places: impl IntoIterator<Item = (&'a App, &'a Destination)>) -> Listed {
        let connections: HashSet<Connection> = places.into_iter().filter_map(|(app, to)| example(app, to)).collect();
        let connections = Vec::from_iter(connections);
        let listed = if connections.is_empty() { Vec::new() } else { self.desktop.listed(&connections) };
        connections.into_iter().zip(listed).filter_map(|(connection, subject)| Some((connection, subject?))).collect()
    }
}

fn document(content: io::Result<Html>, mode: Mode, is_menu: bool) -> Html {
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
            body data-mode=[(!is_menu).then_some(mode)] { (content) @if is_menu { (pin()) } }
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
    fn note(self, is_menu: bool) -> Html {
        let address = if is_menu { "?menu&start" } else { "?start" };
        html! {
            @match self {
                Self::NoFirewall => {
                    (problem_note("Doorman is off, so every app can connect."))
                    div.buttons { a.button href=(address) { "Start Doorman…" } }
                }
                Self::NoProfile => { (problem_note("Doorman is off, so every app can connect. Choose a profile to turn it on.")) }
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
        Kind::BlockList => "Every app may connect, except the ones you switch off.",
        Kind::AllowList => "No app may connect, except the ones you switch on.",
        Kind::Ask => "Doorman asks about each app that you haven’t switched on or off.",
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
        End::Restart => return "the Mac restarts".to_string(),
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
        Host::Any => (None, None),
        Host::Site(site) => (Some(site.home.clone()), None),
        Host::Name(name) | Host::Domain(name) => (Some(name.clone()), None),
        Host::Pattern(pattern) => (pattern.as_str().replace('*', "0").parse().ok(), None),
        Host::Range(range) => (None, Some(range.start())),
        Host::Address(address) => (None, Some(*address)),
    };
    let address = address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    Some(Connection { app: app.clone(), host, address: SocketAddr::new(address, to.port.unwrap_or_default()) })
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
            a aria-current=[matches!(page, Page::Blocklists(_) | Page::List).then_some("page")] href="?blocklists" { "Blocklists" }
            a aria-current=[matches!(page, Page::Streaming).then_some("page")] href="?streaming" { "Streaming sites" }
            a aria-current=[matches!(page, Page::Terminal).then_some("page")] href="?terminal" { "Terminal and AI" }
            a aria-current=[matches!(page, Page::Settings).then_some("page")] href="?settings" { "Settings" }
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

fn percent(part: u64, whole: u64) -> u64 {
    (part as f64 / whole as f64 * 100.0).round() as u64
}

/// What someone has typed as a site: its name, its web address, or nothing for all of them.
fn address_of(text: &str) -> Result<Destination, String> {
    let host = match text.trim() {
        "" | "*" => Host::Any,
        site => typed_site(site).map_err(|_| format!("“{site}” isn’t a site such as example.com."))?,
    };
    Ok(Destination { host, port: None })
}

/// What people call a destination.
fn place_name(destination: &Destination) -> String {
    if *destination == EVERYTHING { "any site".to_string() } else { destination.label() }
}

/// What a data limit is about.
fn limited(profile: &ProfileName, site: &Destination) -> String {
    if *site == EVERYTHING {
        format!("the profile {profile}")
    } else {
        format!("{} in the profile {profile}", place_name(site))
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
}
