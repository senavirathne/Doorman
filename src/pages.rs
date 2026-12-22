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

use crate::{
    Action, Activity, App, AppPath, Connection, DataUse, Destination, Host, Kind, LoggedConnection, Profile,
    ProfileName, Profiles, Rules, Summary, csv, is_browser, question_for_ai, size, summarize,
};

/// What the window needs from the Mac.
pub trait Desktop {
    /// None if the firewall is off.
    fn activity(&self) -> Option<Activity>;

    /// Runs the `doorman` command. The purpose is for whoever enters the password, and an error for the user.
    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String>;

    /// Has the user pick an app. None if they cancel.
    fn choose_app(&self) -> Option<AppPath>;

    /// The log of the last days, today included. None if the firewall is off.
    fn connections(&self, days: u16) -> Option<Vec<LoggedConnection>>;

    /// Puts the text on the clipboard.
    fn copy(&self, text: &str);

    /// Has the user choose a place for the file. Returns false if they cancel.
    fn save(&self, name: &str, contents: &str) -> Result<bool, String>;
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
    Data,
    Connections,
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
            Page::Data => self.data_page(query.text("data") == Some("month")),
            Page::Connections => self.connections_page(&Selection::of(&query), query.text("do")),
        };
        let content = content.unwrap_or_else(|error| html! { main { (problem_note(&error.to_string())) } });
        html! {
            (DOCTYPE)
            html lang="en" {
                head {
                    meta charset="utf-8";
                    title { "Doorman" }
                    meta http-equiv="Content-Security-Policy"
                        content="default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'unsafe-inline'; form-action 'self'";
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
        if query.has("data") {
            return Ok(Page::Data);
        }
        if query.has("connections") {
            return Ok(Page::Connections);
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
            }
        })
    }

    fn data_page(&self, whole_month: bool) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        let amount = |data: &DataUse| if whole_month { data.this_month } else { data.today };
        let activity = self.desktop.activity();
        let is_off = activity.is_none();
        let mut data = activity.unwrap_or_default().data;
        data.retain(|data| amount(data) > 0);
        data.sort_by_key(|data| std::cmp::Reverse(amount(data)));
        let (most, total) = (data.first().map_or(0, amount), data.iter().map(amount).sum());
        let speed = data.iter().map(|data| data.last_second).sum();
        Ok(html! {
            (navigation(&profiles, &Page::Data))
            main data-live {
                h1 { "Data use" }
                @if is_off { (problem_note("Doorman is off, so it can’t count.")) }
                div.kinds role="radiogroup" {
                    a role="radio" aria-checked=(!whole_month) href="?data" { "Today" }
                    a role="radio" aria-checked=(whole_month) href="?data=month" { "This month" }
                }
                p.total { (size(total)) " in total, " (size(speed)) "/s now" }
                ul.data {
                    @for data in &data {
                        li {
                            @let link = in_use.map(|profile| profile.link(&[("app", data.app.as_str())]) + "#clicked");
                            a.app href=[link] { (data.app.name()) }
                            span.bar { i style={ "width:" (percent(amount(data), most)) "%" } {} }
                            span.amount { (size(amount(data))) }
                            span.speed { @if data.last_second > 0 { (size(data.last_second)) "/s" } }
                        }
                    }
                }
                p { "This counts what your apps send and receive over the internet. It leaves out your own network, and what doesn’t use TCP, such as most calls." }
            }
        })
    }

    fn connections_page(&self, selection: &Selection, export: Option<&str>) -> io::Result<Html> {
        /// More would make the page slow. The search finds the others.
        const LIMIT: usize = 300;
        let log = self.desktop.connections(selection.days);
        let is_off = log.is_none();
        let mut summaries = summarize(&log.unwrap_or_default());
        summaries.retain(|summary| selection.includes(summary));
        let question = question_for_ai(&summaries);
        let (note, problem) = match export {
            Some("copy") => {
                self.desktop.copy(&question);
                (Some("Copied, together with a question. Paste it into a chat with an AI."), None)
            }
            Some("save") => match self.desktop.save("Doorman connections.csv", &csv(&summaries)) {
                Ok(is_saved) => (is_saved.then_some("Saved."), None),
                Err(problem) => (None, Some(problem)),
            },
            _ => (None, None),
        };
        let now_or = |browsers: bool| Selection { without_browsers: browsers, ..selection.clone() };
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Connections))
            main {
                h1 { "Connections" }
                @if is_off { (problem_note("Doorman is off, so it can’t show them.")) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(note) = note { p.note role="status" { (note) } }
                div.kinds role="radiogroup" {
                    @for (days, title) in [(1, "Today"), (7, "7 days"), (30, "30 days")] {
                        a role="radio" aria-checked=(days == selection.days)
                            href=(Selection { days, ..selection.clone() }.address(None)) { (title) }
                    }
                }
                form.search {
                    @for (key, value) in selection.fields() {
                        @if key != "search" { input type="hidden" name=(key) value=(value); }
                    }
                    input type="search" name="search" value=(selection.search) placeholder="Search programs and destinations";
                }
                label.option {
                    a.switch role="checkbox" aria-checked=(selection.without_browsers) aria-label="Leave out web browsers"
                        href=(now_or(!selection.without_browsers).address(None)) {}
                    "Leave out web browsers"
                }
                header {
                    p {
                        (summaries.len()) @if summaries.len() == 1 { " line" } @else { " lines" } ", "
                        (size(question.len() as u64)) " of text. They say which sites your programs contacted, so look through them before you share them."
                        @if question.len() > 100_000 { " For an AI, narrow them down first, or save them as a file and attach it." }
                    }
                    a.button href=(selection.address(Some("copy"))) { "Copy for an AI" }
                    a.button href=(selection.address(Some("save"))) { "Save as a file…" }
                }
                table {
                    tr { th { "Program" } th { "Where to" } th.number { "Times" } th.number { "Data" } th.number { "Last" } }
                    @for summary in summaries.iter().take(LIMIT) { (connection_row(summary, selection.days > 1)) }
                }
                @if summaries.len() > LIMIT { p { "The page shows the latest " (LIMIT) ". Search to find the others." } }
            }
        })
    }

    fn profile_page(&self, name: Option<ProfileName>, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let is_wanted = |profile: &&Profile| name.as_ref().map_or(profile.is_in_use, |name| profile.name == *name);
        let shown = profiles.iter().find(is_wanted).or(profiles.iter().find(|profile| profile.is_in_use));
        let shown = shown.ok_or_else(|| io::Error::other("The profile in use is missing."))?;
        let rules = self.rules(&shown.name)?;
        let activity = self.desktop.activity();
        let is_off = activity.is_none();
        let activity = activity.unwrap_or_default();
        let entries = entries(&rules, &activity);
        let (macos, apps): (Vec<_>, Vec<_>) = entries.iter().partition(|entry| is_part_of_macos(&entry.app));
        let list = List { profile: shown, rules: &rules, data: &activity.data, last_clicked: query.get("app") };
        Ok(html! {
            (navigation(&profiles, &Page::Profile(Some(shown.name.clone()))))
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
                @if is_off { (problem_note("Doorman is off, so every app can connect.")) }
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

/// Everything that the rules or the latest activity name, sorted by the apps' names.
fn entries(rules: &Rules, activity: &Activity) -> Vec<Entry> {
    let ruled = rules.iter().map(|rule| (rule.app.clone(), rule.destination.clone()));
    let recent = activity.recent.iter().map(|rule| {
        let host = rule.destination.host.clone();
        (rule.app.clone(), Destination { host, port: None })
    });
    let using_data = activity.data.iter().map(|data| (App::At(data.app.clone()), EVERYTHING));
    let mut entries = BTreeMap::<_, BTreeSet<_>>::new();
    for (app, destination) in ruled.chain(recent).chain(using_data) {
        if app != App::Any || destination != EVERYTHING {
            let destinations = entries.entry((app.name().to_lowercase(), app)).or_default();
            destinations.extend((destination != EVERYTHING).then_some(destination));
        }
    }
    entries.into_iter().map(|((_, app), destinations)| Entry { app, destinations }).collect()
}

/// What the entries of a profile's list have in common.
struct List<'a> {
    profile: &'a Profile,
    rules: &'a Rules,
    data: &'a [DataUse],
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
            li id=[self.was_clicked(entry).then_some("clicked")] {
                @if let App::At(path) = app {
                    (self.switch(app, &EVERYTHING, name))
                    span.app { strong { (name) } small { (path) } }
                    @if let Some(data) = self.data.iter().find(|data| data.app == *path && data.today > 0) {
                        span.amount { (size(data.today)) " today" }
                    }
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

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
struct Selection {
    days: u16,
    search: String,
    without_browsers: bool,
}

impl Selection {
    fn of(query: &Query) -> Self {
        let search = query.text("search").unwrap_or_default().trim().to_string();
        Self { days: query.get("days").unwrap_or(1), search, without_browsers: query.text("browsers") == Some("no") }
    }

    fn includes(&self, summary: &Summary) -> bool {
        let LoggedConnection { program, started_by, host, address, .. } = &summary.latest;
        let host = host.as_ref().map(ToString::to_string).unwrap_or_default();
        let texts = [program.to_string(), started_by.clone(), host, address.to_string()];
        let search = self.search.to_lowercase();
        texts.iter().any(|text| text.to_lowercase().contains(&search))
            && !(self.without_browsers && is_browser(program))
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = vec![("connections", String::new()), ("days", self.days.to_string())];
        fields.extend((!self.search.is_empty()).then(|| ("search", self.search.clone())));
        fields.extend(self.without_browsers.then(|| ("browsers", "no".to_string())));
        fields
    }

    fn address(&self, export: Option<&str>) -> String {
        let mut query = Serializer::new(String::new());
        query.extend_pairs(self.fields());
        if let Some(export) = export {
            query.append_pair("do", export);
        }
        format!("?{}", query.finish())
    }
}

fn connection_row(summary: &Summary, with_day: bool) -> Html {
    let Summary { latest, count, last, sent, received, .. } = summary;
    let port = latest.address.port();
    let place = latest.host.as_ref().map_or(latest.address.ip().to_string(), ToString::to_string);
    html! {
        tr {
            td {
                strong title=(latest.program) { (latest.program.name()) }
                @if !latest.started_by.is_empty() {
                    small title=(latest.started_by) { "started by " (short_names(&latest.started_by)) }
                }
            }
            td {
                (place) @if port != 443 && port != 80 { ":" (port) }
                @if latest.action == Action::Block { " " span.blocked { "Blocked" } }
                @if latest.path.is_some() { small { (latest.url().unwrap_or_default()) } }
            }
            td.number { (count) }
            td.number {
                @if *sent > 0 { "↑ " (size(*sent)) }
                @if *received > 0 { small { "↓ " (size(*received)) } }
            }
            td.number { (format!("{:02}:{:02}", last.hour, last.minute)) @if with_day { small { (last.day) } } }
        }
    }
}

/// The names of the scripts and programs in `LoggedConnection::started_by`, without their folders.
fn short_names(started_by: &str) -> String {
    let short = |part: &str| {
        let path = part.split_once(" (").map_or(part, |(script, _)| script);
        path.rsplit('/').next().unwrap_or_default().to_string()
    };
    started_by.split(" < ").map(short).collect::<Vec<_>>().join(", ")
}

fn navigation(profiles: &[Profile], page: &Page) -> Html {
    let shown = if let Page::Profile(name) = page { name.as_ref() } else { None };
    html! {
        nav {
            a aria-current=[matches!(page, Page::Data).then_some("page")] href="?data" { "Data use" }
            a aria-current=[matches!(page, Page::Connections).then_some("page")] href="?connections" { "Connections" }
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

fn percent(part: u64, whole: u64) -> u64 {
    (part as f64 / whole as f64 * 100.0).round() as u64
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
