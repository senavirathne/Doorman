//! The pages of Doorman's window, for profiles and their lists of apps.
//!
//! The window works like a web browser. Each click opens an address, which may ask for a change, and the
//! answer is the page to show next.

mod blocklists;
mod map;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Display;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use form_urlencoded::Serializer;
use maud::{DOCTYPE, Html, html};

use crate::{
    Action, Activity, App, AppPath, BlocklistStatus, Connection, Countries, Country, DataUse, Day, DayUse, Destination,
    End, Host, Hostname, Kind, Limit, LimitUse, ListAddress, LoggedConnection, Moment, Network, Period, Profile,
    ProfileName, Profiles, RecentConnection, Router, Rule, Rules, Signer, Subscriptions, Summary, csv, is_browser,
    question_for_ai, short_names, size, summarize,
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
                    let words = Rule { action, app, destination, until }.words();
                    self.change_rules(&profile, &words.iter().map(|word| word as &dyn Display).collect::<Vec<_>>())?;
                }
                action => self.set(&profile, &app, &destination, action)?,
            }
        } else if let Some(rule) = query.get::<Rule>("unrule") {
            let words = [vec!["remove".to_string()], rule.words()].concat();
            self.change_rules(&profile, &words.iter().map(|word| word as &dyn Display).collect::<Vec<_>>())?;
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
            Some(action) => self.change_rules(profile, &[&action, app, to]),
            None => self.change_rules(profile, &[&"remove", app, to]),
        }
    }

    /// The list holds the apps that differ from the rest.
    fn put_on_list(&self, profile: &ProfileName, app: &App) -> Result<(), String> {
        let mut others = self.rules(profile).map_err(|error| error.to_string())?;
        others.remove(app, &EVERYTHING);
        self.set(profile, app, &EVERYTHING, Some(opposite(state(&others, &[], app, &EVERYTHING))))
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

    fn data_page(&self, span: &str) -> io::Result<Html> {
        let today = self.desktop.now().day;
        let span = Span::of(span, today);
        let (is_off, apps, speed, chart) = if span == Span::Today {
            let activity = self.desktop.activity();
            let is_off = activity.is_none();
            let data = activity.unwrap_or_default().data;
            let speed: u64 = data.iter().map(|data| data.last_second).sum();
            let apps = data.into_iter().map(|DataUse { app, today, last_second, .. }| (app, today, last_second));
            (is_off, apps.collect(), Some(speed), None)
        } else {
            let history = self.desktop.data_history(DAYS_OF_HISTORY);
            let is_off = history.is_none();
            let history = history.unwrap_or_default();
            let mut sums = BTreeMap::<AppPath, u64>::new();
            for DayUse { app, bytes, .. } in history.iter().filter(|data| span.includes(data.day, today)) {
                *sums.entry(app.clone()).or_default() += bytes;
            }
            let apps = sums.into_iter().map(|(app, bytes)| (app, bytes, 0)).collect();
            (is_off, apps, None, Some(chart(&span.columns(&history, today))))
        };
        let mut apps: Vec<(AppPath, u64, u64)> = apps;
        apps.retain(|(_, bytes, _)| *bytes > 0);
        apps.sort_by_key(|(_, bytes, _)| Reverse(*bytes));
        let (most, total) = (apps.first().map_or(0, |app| app.1), apps.iter().map(|app| app.1).sum());
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        Ok(html! {
            (navigation(&profiles, &Page::Data))
            main data-live[span == Span::Today] {
                h1 { (span.title()) }
                @if is_off { (problem_note("Doorman is off, so it can’t count.")) }
                div.kinds role="radiogroup" {
                    @for (choice, title) in [
                        (Span::Today, "Today"), (Span::month(today), "This month"), (Span::Year, "12 months"),
                    ] {
                        a role="radio" aria-checked=(choice == span) href={ "?data=" (choice.key()) } { (title) }
                    }
                }
                p.total { (size(total)) " in total" @if let Some(speed) = speed { ", " (size(speed)) "/s now" } }
                @if let Some(chart) = &chart { (chart) }
                ul.data {
                    @for (app, bytes, speed) in &apps {
                        li {
                            @let link = in_use.map(|profile| profile.link(&[("app", app.as_str())]) + "#clicked");
                            a.app href=[link] { (app.name()) }
                            span.bar { i style={ "width:" (percent(*bytes, most)) "%" } {} }
                            span.amount { (size(*bytes)) }
                            @if span == Span::Today {
                                span.speed { @if *speed > 0 { (size(*speed)) "/s" } }
                            }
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
        let countries = self.desktop.countries();
        summaries.retain(|summary| selection.includes(summary, countries));
        let question = question_for_ai(&summaries, countries);
        let (note, problem) = match export {
            Some("copy") => {
                self.desktop.copy(&question);
                (Some("Copied, together with a question. Paste it into a chat with an AI."), None)
            }
            Some("save") => match self.desktop.save("Doorman connections.csv", &csv(&summaries, countries)) {
                Ok(is_saved) => (is_saved.then_some("Saved."), None),
                Err(problem) => (None, Some(problem)),
            },
            _ => (None, None),
        };
        let blocked = summaries.iter().take(LIMIT).filter(|summary| summary.latest.action == Action::Block);
        let hosts: BTreeSet<Hostname> = blocked.filter_map(|summary| summary.latest.host.clone()).collect();
        let listed = if hosts.is_empty() { Vec::new() } else { self.desktop.listed(&Vec::from_iter(hosts)) };
        let now_or = |browsers: bool| Selection { without_browsers: browsers, ..selection.clone() };
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Connections))
            main {
                h1 { "Connections" }
                @if is_off { (problem_note("Doorman is off, so it can’t show them.")) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(note) = note { p.note role="status" { (note) } }
                div.controls {
                    div.kinds role="radiogroup" aria-label="Time" {
                        @for (days, title) in [(1, "Today"), (7, "7 days"), (30, "30 days")] {
                            a role="radio" aria-checked=(days == selection.days)
                                href=(Selection { days, ..selection.clone() }.address(None)) { (title) }
                        }
                    }
                    div.kinds role="radiogroup" aria-label="View" {
                        @for (is_map, title) in [(false, "List"), (true, "Map")] {
                            a role="radio" aria-checked=(is_map == selection.is_map)
                                href=(Selection { is_map, ..selection.clone() }.address(None)) { (title) }
                        }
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
                @if let Some(country) = selection.country {
                    p {
                        "Only connections to " (country.name()) ". "
                        a.quiet href=(Selection { country: None, ..selection.clone() }.address(None)) { "Show all countries" }
                    }
                }
                @if selection.is_map {
                    @if countries.is_empty() { (problem_note("The table of countries is missing. Install Doorman again.")) }
                    (map::map(&summaries, countries, selection))
                    p { "The country comes from public records about an address. For large services, it can be the company’s country rather than the server’s." }
                } @else {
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
                    @for summary in summaries.iter().take(LIMIT) {
                        (connection_row(summary, &listed, countries.find(summary.latest.address.ip()), selection.days > 1))
                    }
                }
                @if summaries.len() > LIMIT { p { "The page shows the latest " (LIMIT) ". Search to find the others." } }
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
        let activity = self.desktop.activity();
        let is_off = activity.is_none();
        let activity = activity.unwrap_or_default();
        let entries = entries(&rules, &activity);
        let (macos, apps): (Vec<_>, Vec<_>) =
            entries.iter().partition(|entry| matches!(&entry.app, App::At(app) if app.is_part_of_macos()));
        let now = self.desktop.now();
        let listed = self.listed(entries.iter().flat_map(|entry| &entry.destinations));
        let last_clicked = query.get("app");
        let list = List { profile: shown, rules: &rules, data: &activity.data, listed: &listed, now, last_clicked };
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
                p { a.quiet href=(shown.link(&[("rules", "")])) { "All rules" } " of this profile, and how often they were used" }
                (limit_form(shown))
                @if let Some(usage) = activity.limit.filter(|_| shown.is_in_use) { (limit_use(&usage)) }
                @if profiles.len() > 1 { (self.automatic_use(shown, &profiles)) }
            }
        })
    }

    /// When and where Doorman uses the profile by itself.
    fn automatic_use(&self, profile: &Profile, profiles: &[Profile]) -> Html {
        let routers = self.desktop.routers();
        let is_here = |network: &Network| routers.contains(&network.router);
        let here =
            profiles.iter().find_map(|other| Some((other, other.networks.iter().find(|network| is_here(network))?)));
        html! {
            h2.section { "Automatic use" }
            p { "Doorman uses this profile by itself at the times and on the networks that you choose. Then it goes back to the one before." }
            (schedule_form(profile))
            ul.networks {
                @for network in &profile.networks {
                    li {
                        span.app { strong { (network.name) } small { (network.router) } }
                        @if is_here(network) { span.until { "This network" } }
                        a.quiet aria-label={ "Remove " (network.name) } href=(profile.link(&[("unnetwork", &network.name)])) { "Remove" }
                    }
                }
            }
            @match (routers.first(), here) {
                (None, _) => { p { "This Mac isn’t on a network now." } }
                (_, Some((other, _))) if other.name == profile.name => {}
                (Some(router), here) => {
                    @if let Some((other, _)) = here { p { "This network uses " (other.name) "." } }
                    form.settings {
                        input type="hidden" name="profile" value=(profile.name);
                        input type="hidden" name="router" value=(router);
                        input type="text" name="network" required placeholder="Name of this network" aria-label="Name of this network"
                            value=[here.map(|(_, network)| &network.name)];
                        button.button { "Use on this network" }
                    }
                }
            }
        }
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

    fn rules_page(&self, profile: &ProfileName, problem: Option<String>) -> io::Result<Html> {
        let rules = self.rules(profile)?;
        let profiles = self.profiles.list()?;
        let shown = profiles.iter().find(|other| other.name == *profile);
        let shown = shown.ok_or_else(|| io::Error::other(format!("There is no profile {profile}.")))?;
        let mut uses: Vec<(&Rule, u64, Option<Moment>)> = rules.iter().map(|rule| (rule, 0, None)).collect();
        for logged in self.desktop.connections(DAYS_OF_LOG).unwrap_or_default() {
            let connection = Connection { app: logged.program, host: logged.host, address: logged.address };
            let Some(rule) = rules.deciding_rule(&connection) else { continue };
            if let Some((_, count, last)) = uses.iter_mut().find(|(other, ..)| std::ptr::eq(*other, rule)) {
                *count += 1;
                *last = (*last).max(Some(logged.start));
            }
        }
        uses.sort_by_key(|(_, count, _)| *count);
        let now = self.desktop.now();
        Ok(html! {
            (navigation(&profiles, &Page::Rules(profile.clone())))
            main {
                h1 { "Rules of " (profile) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p { "How many connections of the last " (DAYS_OF_LOG) " days each rule covers. One that covers none may no longer be needed." }
                table.rules {
                    tr { th { "App" } th { "Where to" } th { "What" } th.number { "Times" } th.number { "Last" } th {} }
                    @for (rule, count, last) in &uses {
                        tr {
                            td { strong { (rule.app.name()) } @if let App::At(path) = &rule.app { small { (path) } } }
                            td { @if rule.destination == EVERYTHING { "every address" } @else { (rule.destination) } }
                            td { (rule.action) @if let Some(until) = rule.until { small { "until " (brief(until, now)) } } }
                            td.number { @if *count == 0 { "never" } @else { (count) } }
                            td.number { @if let Some(last) = last { (last.day) } }
                            td.number {
                                a.quiet aria-label={ "Remove " (rule) }
                                    href=(shown.link(&[("rules", ""), ("unrule", &rule.to_string())])) { "Remove" }
                            }
                        }
                    }
                }
                p { a.quiet href=(shown.link(&[])) { "Back to " (profile) } }
            }
        })
    }
}

const SCRIPT_NAME: &str = "pages.js";
const SCRIPT: &str = include_str!("pages.js");
const STYLE: Html = Html::from_already_escaped_const(include_str!("pages.css"));
const DAYS_OF_HISTORY: u16 = 366;
const DAYS_OF_LOG: u16 = 30;
/// As in a schedule, and as on the page.
const DAYS: [(&str, &str); 7] =
    [("mon", "Mon"), ("tue", "Tue"), ("wed", "Wed"), ("thu", "Thu"), ("fri", "Fri"), ("sat", "Sat"), ("sun", "Sun")];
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
            Host::Address(address) => (None, Some(*address)),
        };
        let address = address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let address = SocketAddr::new(address, to.port.unwrap_or_default());
        let is_listed = host.as_ref().is_some_and(|host| listed.contains(host));
        let connection = Connection { app: app.clone(), host, address };
        if is_listed { Some(rules.decide_listed(&connection)) } else { rules.decide(&connection) }
    })
}

/// An app, with the destinations that rules or its latest connections name.
struct Entry {
    app: App,
    destinations: BTreeSet<Destination>,
}

/// Everything that the rules or the latest activity name, sorted by the apps' names.
fn entries(rules: &Rules, activity: &Activity) -> Vec<Entry> {
    let ruled = rules.iter().map(|rule| (rule.app.clone(), rule.destination.clone()));
    let recent = activity.recent.iter().map(|RecentConnection { rule, .. }| {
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
    /// Those of the hosts that are on blocklists.
    listed: &'a [Hostname],
    now: Moment,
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
                    @if let Some(until) = self.rules.find(app, &EVERYTHING).and_then(|rule| rule.until) {
                        span.until { "until " (brief(until, self.now)) }
                    } @else {
                        @let action = opposite(state(self.rules, self.listed, app, &EVERYTHING));
                        @let title = if action == Action::Allow { "Allow" } else { "Block" };
                        a.quiet.brief aria-label={ (title) " " (name) " for an hour" }
                            href={ (self.address(app, &EVERYTHING, &action.to_string())) "&hour" } { (title) " for an hour" }
                    }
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
                                li {
                                    (self.switch(app, destination, &format!("{name} to {destination}")))
                                    (destination)
                                    @if self.is_listed(app, destination) { span.until { "on a blocklist" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether a list is the reason that the destination is blocked.
    fn is_listed(&self, app: &App, to: &Destination) -> bool {
        let blocked = Some(Action::Block);
        state(self.rules, self.listed, app, to) == blocked && state(self.rules, &[], app, to) != blocked
    }

    fn switch(&self, app: &App, to: &Destination, label: &str) -> Html {
        let state = state(self.rules, self.listed, app, to);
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

/// What the data page adds up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    Today,
    /// An earlier day.
    Day(Day),
    /// The month that this day is in.
    Month(Day),
    /// This month and the eleven before it.
    Year,
}

impl Span {
    fn of(key: &str, today: Day) -> Self {
        match key {
            "month" => Self::month(today),
            "year" => Self::Year,
            _ => match (key.parse(), format!("{key}-01").parse()) {
                (Ok(day), _) if day != today => Self::Day(day),
                (_, Ok(month)) => Self::Month(month),
                _ => Self::Today,
            },
        }
    }

    fn month(day: Day) -> Self {
        Self::Month(Day { day: 1, ..day })
    }

    /// `of` reads it.
    fn key(self) -> String {
        match self {
            Self::Today => String::new(),
            Self::Day(day) => day.to_string(),
            Self::Month(day) => format!("{:04}-{:02}", day.year, day.month),
            Self::Year => "year".to_string(),
        }
    }

    fn title(self) -> String {
        match self {
            Self::Today => "Data use".to_string(),
            Self::Day(day) => format!("{} {} {}", day.day, day.month_name(), day.year),
            Self::Month(day) => format!("{} {}", day.month_name(), day.year),
            Self::Year => "Last 12 months".to_string(),
        }
    }

    fn includes(self, day: Day, today: Day) -> bool {
        match self {
            Self::Today => day == today,
            Self::Day(this) => day == this,
            Self::Month(this) => (day.year, day.month) == (this.year, this.month),
            Self::Year => (day.year, day.month) > (today.year - 1, today.month),
        }
    }

    /// A day has the columns of its month, so that the days around it stay in reach.
    fn columns(self, history: &[DayUse], today: Day) -> Vec<Column> {
        let column = |span: Self, name: String, tick: String| {
            let days = history.iter().filter(|data| span.includes(data.day, today));
            Column { address: span.key(), name, tick, bytes: days.map(|data| data.bytes).sum(), is_shown: span == self }
        };
        match self {
            Self::Today => Vec::new(),
            Self::Year => {
                let months = (1..=12).map(|month| {
                    let year = if month > today.month { today.year - 1 } else { today.year };
                    Day { year, month, day: 1 }
                });
                let mut months: Vec<Day> = months.collect();
                months.sort();
                let column = |month: Day| {
                    let span = Self::Month(month);
                    column(span, span.title(), month.month_name()[..3].to_string())
                };
                months.into_iter().map(column).collect()
            }
            Self::Day(month) | Self::Month(month) => {
                let column = |day| {
                    let day = Day { day, ..month };
                    let tick = if day.day % 7 == 1 { day.day.to_string() } else { String::new() };
                    column(Self::Day(day), format!("{} {}", day.day, day.month_name()), tick)
                };
                (1..=month.end_of_month().day).map(column).collect()
            }
        }
    }
}

struct Column {
    /// Leads to the page for just this column.
    address: String,
    name: String,
    tick: String,
    bytes: u64,
    is_shown: bool,
}

/// Columns on one scale. Each says its amount to whoever points at it.
fn chart(columns: &[Column]) -> Html {
    let top = round_up(columns.iter().map(|column| column.bytes).max().unwrap_or_default());
    html! {
        figure aria-label="Data use over time" {
            div.scale { span { (round_size(top)) } span { (round_size(top / 2)) } }
            ol.columns {
                @for Column { address, name, tick, bytes, is_shown } in columns {
                    @let amount = if *bytes == 0 { "nothing".to_string() } else { size(*bytes) };
                    li {
                        a aria-current=[is_shown.then_some("true")] aria-label={ (name) ": " (amount) } href={ "?data=" (address) } {
                            i style={ "height:" (percent(*bytes, top)) "%" } {}
                            span.tip { strong { (amount) } " " (name) }
                        }
                        small { (tick) }
                    }
                }
            }
        }
    }
}

fn round_size(bytes: u64) -> String {
    size(bytes).replace(".00 ", " ").replace(".0 ", " ")
}

/// The next number that is easy to read: 1, 2 or 5 with zeros.
fn round_up(number: u64) -> u64 {
    let step = 10_u64.pow(number.max(1).ilog10());
    [1, 2, 5, 10].into_iter().map(|factor| factor * step).find(|round| *round >= number).unwrap_or(number)
}

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
struct Selection {
    days: u16,
    search: String,
    without_browsers: bool,
    country: Option<Country>,
    /// Shows a map instead of a list.
    is_map: bool,
}

impl Selection {
    fn of(query: &Query) -> Self {
        let search = query.text("search").unwrap_or_default().trim().to_string();
        Self {
            days: query.get("days").unwrap_or(1),
            search,
            without_browsers: query.text("browsers") == Some("no"),
            country: query.get("country"),
            is_map: query.text("view") == Some("map"),
        }
    }

    fn includes(&self, summary: &Summary, countries: &Countries) -> bool {
        let LoggedConnection { program, started_by, host, address, .. } = &summary.latest;
        let host = host.as_ref().map(ToString::to_string).unwrap_or_default();
        let texts = [program.to_string(), started_by.clone(), host, address.to_string()];
        let search = self.search.to_lowercase();
        texts.iter().any(|text| text.to_lowercase().contains(&search))
            && !(self.without_browsers && is_browser(program))
            && (self.country.is_none() || self.country == countries.find(address.ip()))
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = vec![("connections", String::new()), ("days", self.days.to_string())];
        fields.extend((!self.search.is_empty()).then(|| ("search", self.search.clone())));
        fields.extend(self.without_browsers.then(|| ("browsers", "no".to_string())));
        fields.extend(self.country.map(|country| ("country", country.to_string())));
        fields.extend(self.is_map.then(|| ("view", "map".to_string())));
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

fn connection_row(summary: &Summary, listed: &[Hostname], country: Option<Country>, with_day: bool) -> Html {
    let Summary { latest, count, last, sent, received, .. } = summary;
    let port = latest.address.port();
    let is_listed = latest.host.as_ref().is_some_and(|host| listed.contains(host));
    let place = latest.host.as_ref().map_or(latest.address.ip().to_string(), ToString::to_string);
    html! {
        tr {
            td {
                strong title=(latest.program) { (latest.program.name()) }
                @if !latest.started_by.is_empty() {
                    small title=(latest.started_by) { "started by " (short_names(&latest.started_by)) }
                }
                @if latest.signer == Some(Signer::Nobody) { small { "not signed" } }
            }
            td {
                (place) @if port != 443 && port != 80 { ":" (port) }
                @if latest.action == Action::Block {
                    " " span.blocked { @if is_listed { "Blocked by a list" } @else { "Blocked" } }
                }
                @if latest.path.is_some() { small { (latest.url().unwrap_or_default()) } }
                @if let Some(country) = country { small { (country.name()) } }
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

fn limit_form(profile: &Profile) -> Html {
    let limit = profile.limit.map_or_else(|| "a day".to_string(), |limit| limit.to_string());
    let mut words = limit.split(' ').rev(); // such as "500 MB a day"
    let (period, unit, amount) = (words.next(), words.nth(1), words.next());
    html! {
        h2.section { "Data limit" }
        p { "At the limit, apps can’t connect to the internet any more. Doorman warns you before." }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input.quantity type="text" name="amount" required inputmode="decimal" placeholder="500" aria-label="Amount" value=[amount];
            select name="unit" aria-label="Unit" {
                @for name in ["MB", "GB"] { option selected[unit == Some(name)] { (name) } }
            }
            select name="period" aria-label="Time" {
                @for (name, title) in [("day", "a day"), ("month", "a month")] {
                    option value=(name) selected[period == Some(name)] { (title) }
                }
            }
            button.button { "Save this limit" }
            @if profile.limit.is_some() { a.quiet href=(profile.link(&[("unlimit", "")])) { "Remove this limit" } }
        }
    }
}

fn limit_use(LimitUse { used, limit }: &LimitUse) -> Html {
    let period = if limit.period == Period::Day { "today" } else { "this month" };
    html! {
        p.usage {
            meter value=(used) max=(limit.bytes) high=(limit.bytes / 5 * 4) {}
            (size(*used)) " of " (size(limit.bytes)) " used " (period)
        }
    }
}

fn schedule_form(profile: &Profile) -> Html {
    let schedule = profile.schedule.as_ref();
    let time = |minutes: u16| format!("{:02}:{:02}", minutes / 60, minutes % 60);
    html! {
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="schedule" value="";
            @for (index, (key, name)) in DAYS.iter().enumerate() {
                label { input type="checkbox" name=(key) value="on" checked[schedule.is_some_and(|schedule| schedule.days[index])]; (name) }
            }
            span {
                input type="time" name="from" required aria-label="From" value=(time(schedule.map_or(9 * 60, |schedule| schedule.from)));
                " to "
                input type="time" name="to" required aria-label="To" value=(time(schedule.map_or(17 * 60, |schedule| schedule.to)));
            }
            button.button { "Save these times" }
            @if schedule.is_some() { a.quiet href=(profile.link(&[("unschedule", "")])) { "Remove these times" } }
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
