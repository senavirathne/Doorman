//! The pages of Doorman's window, for profiles and their lists of apps.
//!
//! The window works like a web browser. Each click opens an address, which may ask for a change, and the
//! answer is the page to show next.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Display;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use form_urlencoded::Serializer;
use maud::{DOCTYPE, Html, html};

use crate::{Action, App, AppPath, Connection, Destination, Host, Kind, Profile, ProfileName, Profiles, Rule, Rules};

/// What the window needs from the Mac.
pub trait Desktop {
    /// The latest connections, newest first. None if the firewall is off.
    fn recent(&self) -> Option<Vec<Rule>>;

    /// Runs the `doorman` command. The purpose is for whoever enters the password, and an error for the user.
    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String>;

    /// Has the user pick an app. None if they cancel.
    fn choose_app(&self) -> Option<AppPath>;
}

/// What the web view gets for an address.
pub struct PageAnswer {
    pub content_type: &'static str,
    pub body: String,
}

pub struct Pages<D> {
    profiles: Profiles,
    desktop: D,
}

enum Page {
    /// Without a name, the profile in use.
    Profile(Option<ProfileName>),
    New,
}

impl<D: Desktop> Pages<D> {
    pub fn new(profiles: Profiles, desktop: D) -> Self {
        Self { profiles, desktop }
    }

    /// Makes the change that the address asks for, and returns the page to show next. `SCRIPT_NAME` is the
    /// one address that is no page.
    pub fn open(&self, address: &str) -> PageAnswer {
        if address.ends_with(SCRIPT_NAME) {
            return PageAnswer { content_type: "text/javascript", body: SCRIPT.to_string() };
        }
        PageAnswer { content_type: "text/html", body: self.page(address).into_string() }
    }

    fn page(&self, address: &str) -> Html {
        let query = Query::of(address);
        let (page, problem) = match self.change(&query) {
            Ok(page) => (page, None),
            Err(problem) if query.has("add") => (Page::New, Some(problem)),
            Err(problem) => (Page::Profile(query.get("profile")), Some(problem)),
        };
        let content = match page {
            Page::Profile(name) => self.profile_page(name, &query, problem),
            Page::New => self.new_page(problem),
        };
        let content = content.unwrap_or_else(|error| html! { main { (problem_note(&error.to_string())) } });
        html! {
            (DOCTYPE)
            html lang="en" {
                head {
                    meta charset="utf-8";
                    title { "Doorman" }
                    meta http-equiv="Content-Security-Policy"
                        content="default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; form-action 'self'";
                    style { (STYLE) }
                    script defer src=(SCRIPT_NAME) {}
                }
                body { (content) }
            }
        }
    }

    /// Without a change to make, this only says which page the address is for.
    fn change(&self, query: &Query) -> Result<Page, String> {
        if query.has("new") {
            return Ok(Page::New);
        }
        if let Some(name) = query.text("add") {
            let name: ProfileName = name.parse().map_err(|_| format!("“{name}” can’t be the name of a profile."))?;
            let kind: Kind = query.get("kind").ok_or("Choose what kind of profile it is.")?;
            self.change_profiles(&format!("add the profile {name}"), &[&"add-profile", &name, &kind])?;
            return Ok(Page::Profile(Some(name)));
        }
        let Some(profile) = query.get::<ProfileName>("profile") else { return Ok(Page::Profile(None)) };
        if query.has("use") {
            self.change_profiles(&format!("use the profile {profile}"), &[&"profile", &profile])?;
        } else if query.has("remove") {
            self.change_profiles(&format!("remove the profile {profile}"), &[&"remove-profile", &profile])?;
            return Ok(Page::Profile(None));
        } else if let Some(kind) = query.get("kind") {
            self.set(&profile, &App::Any, &EVERYTHING, action_of(kind))?;
        } else if query.has("pick") {
            if let Some(app) = self.desktop.choose_app() {
                self.put_on_list(&profile, &App::At(app))?;
            }
        } else if let (Some(app), Some(destination)) = (query.get("app"), query.get("to")) {
            self.set(&profile, &app, &destination, query.get("set"))?;
        }
        Ok(Page::Profile(Some(profile)))
    }

    /// Allows or blocks an app's connections to a destination, or has Doorman ask about them again. A rule is
    /// only there if it makes a difference.
    fn set(&self, profile: &ProfileName, app: &App, to: &Destination, wanted: Option<Action>) -> Result<(), String> {
        let rules = self.rules(profile).map_err(|error| error.to_string())?;
        let mut others = rules.clone();
        others.remove(app, to);
        let needed = wanted.filter(|_| state(&others, app, to) != wanted);
        match needed {
            _ if needed == rules.find(app, to) => Ok(()),
            Some(action) => self.change_rules(profile, &[&action, app, to]),
            None => self.change_rules(profile, &[&"remove", app, to]),
        }
    }

    /// The list holds the apps that differ from the rest.
    fn put_on_list(&self, profile: &ProfileName, app: &App) -> Result<(), String> {
        let mut others = self.rules(profile).map_err(|error| error.to_string())?;
        others.remove(app, &EVERYTHING);
        self.set(profile, app, &EVERYTHING, Some(opposite(state(&others, app, &EVERYTHING))))
    }

    fn change_rules(&self, profile: &ProfileName, words: &[&dyn Display]) -> Result<(), String> {
        let file = self.profiles.rules(profile).map_err(|error| error.to_string())?;
        let words: Vec<String> = words.iter().map(ToString::to_string).collect();
        let purpose = format!("Doorman will change the profile {profile}:\n{}", words.join(" "));
        self.run(&purpose, &file.path().to_string_lossy(), &words)
    }

    fn change_profiles(&self, purpose: &str, words: &[&dyn Display]) -> Result<(), String> {
        let words: Vec<String> = words.iter().map(ToString::to_string).collect();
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
            (navigation(&self.profiles.list()?, None))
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
            }
        })
    }

    fn profile_page(&self, name: Option<ProfileName>, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let is_wanted = |profile: &&Profile| name.as_ref().map_or(profile.is_in_use, |name| profile.name == *name);
        let shown = profiles.iter().find(is_wanted).or(profiles.iter().find(|profile| profile.is_in_use));
        let shown = shown.ok_or_else(|| io::Error::other("The profile in use is missing."))?;
        let rules = self.rules(&shown.name)?;
        let recent = self.desktop.recent();
        let entries = entries(&rules, recent.as_deref().unwrap_or_default());
        let (macos, apps): (Vec<_>, Vec<_>) = entries.iter().partition(|entry| is_part_of_macos(&entry.app));
        let list = List { profile: shown, rules: &rules, last_clicked: query.get("app") };
        Ok(html! {
            (navigation(&profiles, Some(&shown.name)))
            main {
                header {
                    h1 { (shown.name) }
                    @if shown.is_in_use {
                        span.in-use { "In use" }
                    } @else {
                        a.button href=(shown.link(&[("use", "")])) { "Use this profile" }
                        a.quiet href=(shown.link(&[("remove", "")])) { "Remove this profile" }
                    }
                }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if recent.is_none() { (problem_note("Doorman is off, so every app can connect.")) }
                div.kinds role="radiogroup" {
                    @for kind in KINDS {
                        a role="radio" aria-checked=(kind == shown.kind) href=(shown.link(&[("kind", &kind.to_string())])) {
                            (title(kind))
                        }
                    }
                }
                p { (explanation(shown.kind)) }
                header {
                    h2 { "Apps" }
                    a.button href=(shown.link(&[("pick", "")])) { "Add an app…" }
                }
                @if apps.is_empty() { p.empty { "Apps appear here when they connect." } }
                ul { @for entry in apps { (list.entry(entry)) } }
                @if !macos.is_empty() {
                    details open[macos.iter().any(|entry| list.was_clicked(entry))] {
                        summary { "Parts of macOS (" (macos.len()) ")" }
                        ul { @for entry in macos { (list.entry(entry)) } }
                    }
                }
            }
        })
    }
}

const SCRIPT_NAME: &str = "pages.js";
const SCRIPT: &str = include_str!("pages.js");
const STYLE: Html = Html::from_already_escaped_const(include_str!("pages.css"));
const EVERYTHING: Destination = Destination { host: Host::Any, port: None };
const KINDS: [Kind; 3] = [Kind::BlockList, Kind::AllowList, Kind::Ask];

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

/// What the rule for everything says in a profile of this kind.
fn action_of(kind: Kind) -> Option<Action> {
    match kind {
        Kind::BlockList => Some(Action::Allow),
        Kind::AllowList => Some(Action::Block),
        Kind::Ask => None,
    }
}

fn opposite(state: Option<Action>) -> Action {
    if state == Some(Action::Allow) { Action::Block } else { Action::Allow }
}

/// What the rules do with an app's connections to a destination. None if Doorman asks.
fn state(rules: &Rules, app: &App, to: &Destination) -> Option<Action> {
    rules.find(app, to).or_else(|| {
        let App::At(app) = app else { return None };
        let (host, address) = match &to.host {
            Host::Any => (None, None),
            Host::Name(name) | Host::Domain(name) => (Some(name.clone()), None),
            Host::Address(address) => (None, Some(*address)),
        };
        let address = address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let address = SocketAddr::new(address, to.port.unwrap_or_default());
        rules.decide(&Connection { app: app.clone(), host, address })
    })
}

/// Whether it is one of the many background programs that nobody has installed or opened.
fn is_part_of_macos(app: &App) -> bool {
    let App::At(path) = app else { return false };
    let folders = ["/System", "/usr/libexec", "/usr/sbin", "/sbin"];
    let is_inside = |folder: &str| folder.parse().is_ok_and(|folder: AppPath| folder.contains(path));
    folders.into_iter().any(is_inside) && !path.as_str().contains("/Applications/")
}

/// An app, with the destinations that rules or its latest connections name.
struct Entry {
    app: App,
    destinations: BTreeSet<Destination>,
}

fn entries(rules: &Rules, recent: &[Rule]) -> Vec<Entry> {
    let mut entries = BTreeMap::<_, BTreeSet<_>>::new();
    let recent = recent.iter().map(|rule| (&rule.app, Destination { host: rule.destination.host.clone(), port: None }));
    for (app, destination) in rules.iter().map(|rule| (&rule.app, rule.destination.clone())).chain(recent) {
        if (app, &destination) != (&App::Any, &EVERYTHING) {
            let destinations = entries.entry((app.name().to_lowercase(), app)).or_default();
            destinations.extend((destination != EVERYTHING).then_some(destination));
        }
    }
    entries.into_iter().map(|((_, app), destinations)| Entry { app: app.clone(), destinations }).collect()
}

/// What the entries of a profile's list have in common.
struct List<'a> {
    profile: &'a Profile,
    rules: &'a Rules,
    /// Its details stay open.
    last_clicked: Option<App>,
}

impl List<'_> {
    fn was_clicked(&self, entry: &Entry) -> bool {
        self.last_clicked.as_ref() == Some(&entry.app)
    }

    fn entry(&self, entry: &Entry) -> Html {
        let Entry { app, destinations } = entry;
        let name = app.name();
        html! {
            li {
                @if let App::At(path) = app {
                    (self.switch(app, &EVERYTHING, name))
                    span.app { strong { (name) } small { (path) } }
                    @if self.profile.kind == Kind::Ask && self.rules.find(app, &EVERYTHING).is_some() {
                        a.quiet aria-label={ "Ask again about " (name) } href=(self.address(app, &EVERYTHING, "ask")) { "Ask again" }
                    }
                } @else {
                    span.app { strong { (name) } }
                }
                @if !destinations.is_empty() {
                    details open[*app == App::Any || self.was_clicked(entry)] {
                        summary { (destinations.len()) @if destinations.len() == 1 { " destination" } @else { " destinations" } }
                        ul {
                            @for destination in destinations {
                                li { (self.switch(app, destination, &format!("{name} to {destination}"))) (destination) }
                            }
                        }
                    }
                }
            }
        }
    }

    fn switch(&self, app: &App, to: &Destination, label: &str) -> Html {
        let state = state(self.rules, app, to);
        let checked = match state {
            Some(Action::Allow) => "true",
            Some(Action::Block) => "false",
            None => "mixed",
        };
        let address = self.address(app, to, &opposite(state).to_string());
        html! { a.switch role="checkbox" aria-checked=(checked) aria-label=(label) href=(address) {} }
    }

    fn address(&self, app: &App, to: &Destination, set: &str) -> String {
        self.profile.link(&[("app", &app.to_string()), ("to", &to.to_string()), ("set", set)])
    }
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

fn navigation(profiles: &[Profile], shown: Option<&ProfileName>) -> Html {
    html! {
        nav {
            h2 { "Profiles" }
            @for profile in profiles {
                a.in-use[profile.is_in_use] aria-current=[(shown == Some(&profile.name)).then_some("page")] href=(profile.link(&[])) {
                    (profile.name)
                }
            }
            a.quiet href="?new" { "New profile" }
        }
    }
}

fn problem_note(problem: &str) -> Html {
    html! { p.problem role="alert" { (problem) } }
}

/// The part of an address behind the question mark.
struct Query(HashMap<String, String>);

impl Query {
    fn of(address: &str) -> Self {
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
