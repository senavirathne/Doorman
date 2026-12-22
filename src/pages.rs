//! The pages of Doorman's window, for profiles and their lists of apps.
//!
//! The window works like a web browser. Each click opens an address, which may ask for a change, and the
//! answer is the page to show next.

mod blocklists;
mod connections;
mod data;
mod map;
mod profile;
mod rules;
mod speed;

use std::collections::{BTreeSet, HashMap};
use std::fmt::Display;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use form_urlencoded::Serializer;
use maud::{DOCTYPE, Html, html};

use self::connections::Selection;
use crate::{
    Action, Activity, App, AppPath, BlocklistStatus, Connection, Countries, DayUse, Destination, End, Host, Hostname,
    Kind, Limit, ListAddress, LoggedConnection, Moment, Profile, ProfileName, Profiles, Router, Rule, Rules, Speed,
    Subscriptions,
};

/// What the window needs from the Mac.
pub trait Desktop {
    /// None if the firewall is off.
    fn activity(&self) -> Option<Activity>;

    /// Runs the `doorman` command. The purpose is for whoever enters the password, and an error for the user.
    fn run_as_administrator(&self, purpose: &str, arguments: &[&str]) -> Result<(), String>;

    /// Has the user pick an app. None if they cancel.
    fn choose_app(&self) -> Option<AppPath>;

    /// The apps' data on each of the last days, today included. None if the firewall is off.
    fn data_history(&self, days: u16) -> Option<Vec<DayUse>>;

    fn now(&self) -> Moment;

    /// What the firewall has of the blocklists in use. None if it is off.
    fn blocklists(&self) -> Vec<BlocklistStatus>;

    /// Those of the hosts that are on a blocklist.
    fn listed(&self, hosts: &[Hostname]) -> Vec<Hostname>;

    /// Those that connect this Mac to the internet. None if the firewall is off.
    fn routers(&self) -> Vec<Router>;

    /// Tells where addresses are.
    fn countries(&self) -> &Countries;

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
    Blocklists,
    Rules(ProfileName),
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
            Err(problem) if query.has("blocklists") => (Page::Blocklists, Some(problem)),
            Err(problem) if query.has("rules") => {
                (query.get("profile").map_or(Page::Profile(None), Page::Rules), Some(problem))
            }
            Err(problem) => (Page::Profile(query.get("profile")), Some(problem)),
        };
        let content = match page {
            Page::Profile(name) => self.profile_page(name, &query, problem),
            Page::New => self.new_page(problem),
            Page::Data => self.data_page(query.text("data").unwrap_or_default()),
            Page::Connections => self.connections_page(&Selection::of(&query), query.text("do")),
            Page::Blocklists => self.blocklists_page(problem),
            Page::Rules(profile) => self.rules_page(&profile, problem),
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
        if query.has("blocklists") {
            self.change_blocklists(query)?;
            return Ok(Page::Blocklists);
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
        } else if let (true, Some(speed)) = (query.has("slow"), query.get::<Speed>("speed")) {
            let domain = query.text("domain").unwrap_or_default().trim();
            let destinations = speed::chosen(query.text("site"), domain)?;
            self.change_rules(&profile, speed::command(&destinations, speed))?;
        } else if let (true, Some(app), Some(to)) = (query.has("fast"), query.get::<App>("app"), query.text("to")) {
            self.change_rules(&profile, words(&[&"slow", &app, &to, &"never"]))?;
        } else if let (Some(amount), Some(unit), Some(period)) =
            (query.text("amount"), query.text("unit"), query.text("period"))
        {
            let limit = format!("{amount} {unit} a {period}");
            limit.parse::<Limit>().map_err(|_| format!("“{amount}” isn’t an amount."))?;
            let purpose = format!("limit the profile {profile} to {limit}");
            self.change_profiles(&purpose, &[&"limit", &profile, &amount, &unit, &"a", &period])?;
        } else if query.has("unlimit") {
            self.change_profiles(
                &format!("remove the limit of the profile {profile}"),
                &[&"limit", &profile, &"none"],
            )?;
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

    fn change_blocklists(&self, query: &Query) -> Result<(), String> {
        for (key, verb, purpose) in [
            ("add-list", "add-blocklist", "block the hosts on this list"),
            ("remove-list", "remove-blocklist", "no longer block the hosts on this list"),
        ] {
            if let Some(address) = query.text(key) {
                let mistake = |_| format!("“{address}” isn’t the address of a list. That starts with https://.");
                let address: ListAddress = address.parse().map_err(mistake)?;
                self.change_profiles(&format!("{purpose}:\n{address}"), &[&verb, &address])?;
            }
        }
        Ok(())
    }

    /// Allows or blocks an app's connections to a destination, or has Doorman ask about them again. A rule is
    /// only there if it makes a difference.
    fn set(&self, profile: &ProfileName, app: &App, to: &Destination, wanted: Option<Action>) -> Result<(), String> {
        let rules = self.rules(profile).map_err(|error| error.to_string())?;
        let mut others = rules.clone();
        others.remove(app, to);
        let listed = self.listed([to]);
        let needed = wanted.filter(|_| state(&others, &listed, app, to) != wanted);
        match needed {
            _ if needed == rules.find(app, to).map(|rule| rule.action) => Ok(()),
            Some(action) => self.change_rules(profile, words(&[&action, app, to])),
            None => self.change_rules(profile, words(&[&"remove", app, to])),
        }
    }

    /// The list holds the apps that differ from the rest.
    fn put_on_list(&self, profile: &ProfileName, app: &App) -> Result<(), String> {
        let mut others = self.rules(profile).map_err(|error| error.to_string())?;
        others.remove(app, &EVERYTHING);
        self.set(profile, app, &EVERYTHING, Some(opposite(state(&others, &[], app, &EVERYTHING))))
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
            }
        })
    }

    fn blocklists_page(&self, problem: Option<String>) -> io::Result<Html> {
        let chosen = Subscriptions::new(self.profiles.file_in_use()).list()?;
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Blocklists))
            main {
                @if let Some(problem) = &problem { (problem_note(problem)) }
                (blocklists::page(&chosen, &self.desktop.blocklists(), self.desktop.now()))
            }
        })
    }

    /// Those of the hosts that are on blocklists.
    fn listed<'a>(&self, destinations: impl IntoIterator<Item = &'a Destination>) -> Vec<Hostname> {
        let host = |to: &Destination| if let Host::Name(name) = &to.host { Some(name.clone()) } else { None };
        let hosts: BTreeSet<Hostname> = destinations.into_iter().filter_map(host).collect();
        if hosts.is_empty() { Vec::new() } else { self.desktop.listed(&hosts.into_iter().collect::<Vec<_>>()) }
    }
}

const SCRIPT_NAME: &str = "pages.js";
const SCRIPT: &str = include_str!("pages.js");
const STYLE: Html = Html::from_already_escaped_const(include_str!("pages.css"));
/// As in a schedule, and as on the page.
const DAYS: [(&str, &str); 7] =
    [("mon", "Mon"), ("tue", "Tue"), ("wed", "Wed"), ("thu", "Thu"), ("fri", "Fri"), ("sat", "Sat"), ("sun", "Sun")];
const EVERYTHING: Destination = Destination { host: Host::Any, port: None };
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

fn action_of(kind: Kind) -> Option<Action> {
    match kind {
        Kind::BlockList => Some(Action::Allow),
        Kind::AllowList => Some(Action::Block),
        Kind::Ask => None,
    }
}

/// Without the day if that is today.
fn brief(end: End, now: Moment) -> String {
    let moment = match end {
        End::At(moment) => moment,
        End::Quit => return "it quits".to_string(),
        End::Restart => return "the Mac restarts".to_string(),
    };
    let time = format!("{:02}:{:02}", moment.hour, moment.minute);
    if moment.day == now.day { time } else { format!("{} {} {time}", moment.day.day, moment.day.month_name()) }
}

fn opposite(state: Option<Action>) -> Action {
    if state == Some(Action::Allow) { Action::Block } else { Action::Allow }
}

/// What Doorman does with an app's connections to a destination, given the hosts on blocklists. None if it asks.
fn state(rules: &Rules, listed: &[Hostname], app: &App, to: &Destination) -> Option<Action> {
    rules.find(app, to).map(|rule| rule.action).or_else(|| {
        let App::At(app) = app else { return None };
        let (host, address) = match &to.host {
            Host::Any => (None, None),
            Host::Name(name) | Host::Domain(name) => (Some(name.clone()), None),
            Host::Pattern(start, end) => (format!("{start}0{end}").parse().ok(), None), // stands for the others
            Host::Address(address) => (None, Some(*address)),
        };
        let address = address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let address = SocketAddr::new(address, to.port.unwrap_or_default());
        let is_listed = host.as_ref().is_some_and(|host| listed.contains(host));
        let connection = Connection { app: app.clone(), host, address };
        if is_listed { Some(rules.decide_listed(&connection)) } else { rules.decide(&connection) }
    })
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

fn navigation(profiles: &[Profile], page: &Page) -> Html {
    let shown = if let Page::Profile(name) = page { name.as_ref() } else { None };
    html! {
        nav {
            a aria-current=[matches!(page, Page::Data).then_some("page")] href="?data" { "Data use" }
            a aria-current=[matches!(page, Page::Connections).then_some("page")] href="?connections" { "Connections" }
            a aria-current=[matches!(page, Page::Blocklists).then_some("page")] href="?blocklists" { "Blocklists" }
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
