//! The simple mode: what people need every day, in the menu and in the window. The other pages are the advanced mode.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::blocklists::grouped;
use super::overview::{Entry, Overview, by_site, usage};
use super::speed::QUALITIES;
use super::{Desktop, EVERYTHING, Pages, brief, example, mode_switch, opposite, percent, problem_note, state};
use crate::blocklists::ADS;
use crate::speed::SITES;
use crate::{Action, App, BlocklistStatus, Destination, ListsInUse, MenuData, Mode, Profile, Site, Speed, size};

const LIMITS: [&str; 8] = [
    "250 MB a day",
    "500 MB a day",
    "1 GB a day",
    "2 GB a day",
    "5 GB a month",
    "10 GB a month",
    "20 GB a month",
    "50 GB a month",
];

/// What the simple menu and the simple window have in common.
pub(super) struct Simple<'a> {
    pub(super) overview: &'a Overview<'a>,
    pub(super) is_menu: bool,
    /// Its sites are open at first.
    pub(super) clicked: Option<App>,
    /// What went wrong with the last click.
    pub(super) problem: Option<String>,
}

/// One of the things to choose from.
struct Choice {
    value: String,
    title: String,
    is_chosen: bool,
}

impl<D: Desktop> Pages<D> {
    pub(super) fn simple_window(&self, clicked: Option<App>, problem: Option<String>) -> io::Result<Html> {
        let lists = ListsInUse::new(self.profiles.file_in_use()).list()?;
        let blocks_ads = lists.iter().any(|source| source.to_string() == ADS);
        let list = self.desktop.blocklists().into_iter().find(|list| list.source.to_string() == ADS);
        let ads = ads(blocks_ads, list.as_ref());
        self.overview(|overview| Simple { overview, is_menu: false, clicked, problem }.window(&ads))
    }
}

impl Simple<'_> {
    pub(super) fn menu(&self) -> Html {
        html! {
            main.menu.simple data-live="?menu" {
                header { (self.total()) (self.profiles()) }
                (self.notes())
                (self.apps())
                footer {
                    a href="open" { "Open Doorman…" }
                    (mode_switch(Mode::Simple, true))
                }
            }
        }
    }

    fn window(&self, ads: &Html) -> Html {
        html! {
            main.simple data-live="?" {
                header { (self.total()) }
                (self.notes())
                div.parts {
                    section { h2 { "Apps" } (self.apps()) }
                    section {
                        h2 { "Save data" }
                        ul.card {
                            li { (ads) }
                            li {
                                span.app { strong { "Video quality" } small { "On streaming sites" } }
                                (self.qualities())
                            }
                            li {
                                span.app { strong { "Data limit" } small { "Then every app stops" } }
                                (self.limits())
                            }
                            @if self.overview.profiles.len() > 1 {
                                li { span.app { strong { "Profile" } small { "Each has switches of its own" } } (self.profiles()) }
                            }
                        }
                    }
                }
                (mode_switch(Mode::Simple, false))
            }
        }
    }

    fn total(&self) -> Html {
        let chosen = self.overview.settings.menu_data;
        let time = |time: MenuData| Choice::new(&time.to_string(), time.when(), time == chosen);
        html! {
            div.total { strong { (size(self.overview.bytes)) } (self.list("menu-data", "Time", MenuData::ALL.map(time).into())) }
        }
    }

    fn notes(&self) -> Html {
        html! {
            @if self.overview.is_off { (problem_note("Doorman is off, so every app can connect.")) }
            @if let Some(problem) = &self.problem { (problem_note(problem)) }
            @if let Some(limit) = &self.overview.limit { (usage(limit)) }
        }
    }

    fn apps(&self) -> Html {
        let Overview { apps, macos, is_off, .. } = self.overview;
        let most = apps.iter().map(|entry| entry.bytes).max().unwrap_or_default().max(1);
        let macos: u64 = macos.iter().map(|entry| entry.bytes).sum();
        html! {
            @if !is_off && apps.is_empty() { p { "No app has connected yet." } }
            div.apps.card data-list { @for entry in apps { (self.app(entry, most)) } }
            @if macos > 0 { p.macos { "Parts of macOS" span.amount { (size(macos)) } } }
        }
    }

    /// It opens to show its sites.
    fn app(&self, Entry { app: path, bytes, places, .. }: &Entry, most: u64) -> Html {
        let app = App::At(path.clone());
        let was_clicked = self.clicked.as_ref() == Some(&app);
        let (sites, addresses) = by_site(places);
        let state = |to: &Destination| state(self.overview.rules, self.overview.listed, &app, to);
        let is_on = |(_, hosts): &&(Site, Vec<&Destination>)| hosts.iter().any(|to| state(to) == Some(Action::Allow));
        let exceptions: Vec<&str> = match state(&EVERYTHING) {
            Some(Action::Block) => sites.iter().filter(is_on).map(|(site, _)| site.name.as_str()).collect(),
            _ => Vec::new(),
        };
        html! {
            details data-key=(path) open[was_clicked] id=[was_clicked.then_some("clicked")] {
                summary title=(path) aria-label={ "Sites of " (path.name()) } {
                    img src=(icon("app", path.as_str())) alt="" width="28" height="28";
                    span.app {
                        strong { (path.name()) }
                        span.bar { i style={ "width:" (percent(*bytes, most)) "%" } {} }
                        @match exceptions[..] {
                            [] => {}
                            [one] => { small { "Off, except " (one) } }
                            [one, other] => { small { "Off, except " (one) " and " (other) } }
                            _ => { small { "Off, except " (exceptions.len()) " sites" } }
                        }
                    }
                    span.amount { @if *bytes > 0 { (size(*bytes)) } @else { "–" } }
                    (self.switch(path.name(), state(&EVERYTHING), &[("app", path.as_str())]))
                }
                ul data-list { @for (site, hosts) in &sites { (self.site(&app, site, hosts)) } }
                @if sites.is_empty() && addresses.is_empty() {
                    p { "No sites lately." }
                } @else if !addresses.is_empty() {
                    p { @if !sites.is_empty() { "And " } (addresses.len()) @if addresses.len() == 1 { " address" } @else { " addresses" } " without a name" }
                }
            }
        }
    }

    /// All of its hosts together.
    fn site(&self, app: &App, site: &Site, hosts: &[&Destination]) -> Html {
        let Overview { rules, listed, now, .. } = self.overview;
        let states: Vec<_> = hosts.iter().map(|to| state(rules, listed, app, to)).collect();
        let state = states[0].filter(|_| states.iter().all(|state| *state == states[0]));
        let blocked = hosts.iter().zip(&states).filter(|(_, state)| **state == Some(Action::Block));
        let blocked: Vec<_> = blocked.filter_map(|(to, _)| example(app, to)).collect();
        let is_blocking = |connection| rules.deciding_rule(connection).filter(|rule| rule.action == Action::Block);
        let until = blocked.iter().find_map(|connection| is_blocking(connection)?.until);
        let note = if let Some(end) = until {
            Some(format!("blocked until {}", brief(end, *now)))
        } else if blocked.iter().any(|connection| listed.contains_key(connection)) {
            Some("on a blocklist".to_string())
        } else {
            (!blocked.is_empty() && blocked.len() < hosts.len()).then(|| "partly blocked".to_string())
        };
        let (label, home) = (format!("{} to {}", app.name(), site.name), site.home.as_str());
        html! {
            li data-key=(site.name) {
                img src=(icon("site", home)) alt="" width="18" height="18" loading="lazy";
                span.app { (site.name) }
                @if let Some(note) = note { small { (note) } }
                (self.switch(&label, state, &[("app", &app.to_string()), ("site", home)]))
            }
        }
    }

    /// Only if there is a choice.
    fn profiles(&self) -> Html {
        let choice = |profile: &Profile| {
            let name = profile.name.to_string();
            Choice::new(&name, &name, profile.is_in_use)
        };
        let profiles = self.overview.profiles;
        html! { @if profiles.len() > 1 { (self.list("use", "Profile", profiles.iter().map(choice).collect())) } }
    }

    /// One for the videos of every site.
    fn qualities(&self) -> Html {
        let limit_for = |host: &&str| {
            let to: Destination = host.parse().ok()?;
            let mut limits = self.overview.rules.speed_limits();
            limits.find(|limit| limit.app == App::Any && limit.destination == to).map(|limit| limit.speed)
        };
        let limits: Vec<Option<Speed>> = SITES.iter().flat_map(|(_, hosts)| *hosts).map(limit_for).collect();
        let is_one = limits.iter().all(|limit| *limit == limits[0]);
        let mut choices = vec![Choice::new("never", "Full", is_one && limits[0].is_none())];
        choices.extend(QUALITIES.iter().rev().map(|(speed, quality)| {
            Choice::new(
                speed,
                &format!("About {quality}"),
                is_one && limits[0].is_some() && limits[0] == speed.parse().ok(),
            )
        }));
        self.list("quality", "Video quality", with_present(choices, "As in the advanced mode"))
    }

    fn limits(&self) -> Html {
        let present = self.overview.profiles.iter().find(|profile| profile.is_in_use).and_then(|profile| profile.limit);
        let mut choices = vec![Choice::new("none", "None", present.is_none())];
        choices
            .extend(LIMITS.map(|limit| Choice::new(limit, limit, present.is_some() && present == limit.parse().ok())));
        let present = present.map(|limit| limit.to_string()).unwrap_or_default();
        self.list("limit", "Data limit", with_present(choices, &present))
    }

    /// What someone chooses applies at once.
    fn list(&self, name: &str, label: &str, choices: Vec<Choice>) -> Html {
        html! {
            form.at-once {
                @if self.is_menu { input type="hidden" name="menu"; }
                select name=(name) aria-label=(label) {
                    @for Choice { value, title, is_chosen } in &choices { option value=(value) selected[*is_chosen] { (title) } }
                }
            }
        }
    }

    fn switch(&self, label: &str, state: Option<Action>, place: &[(&str, &str)]) -> Html {
        let checked = match state {
            Some(Action::Allow) => "true",
            Some(Action::Block) => "false",
            None => "mixed",
        };
        let menu = self.is_menu.then_some(("menu", ""));
        let set = opposite(state).to_string();
        let change = place.iter().copied().chain([("set", set.as_str())]);
        let change = Serializer::new(String::new()).extend_pairs(menu).extend_pairs(change).finish();
        html! { a.switch role="checkbox" aria-checked=(checked) aria-label=(label) href={ "?" (change) } {} }
    }
}

impl Choice {
    fn new(value: &str, title: &str, is_chosen: bool) -> Self {
        Self { value: value.to_string(), title: title.to_string(), is_chosen }
    }
}

/// Adds what is chosen if that is none of the choices.
fn with_present(mut choices: Vec<Choice>, title: &str) -> Vec<Choice> {
    if !choices.iter().any(|choice| choice.is_chosen) {
        choices.push(Choice::new("", title, true));
    }
    choices
}

fn ads(is_blocked: bool, list: Option<&BlocklistStatus>) -> Html {
    let note = match list.filter(|_| is_blocked) {
        Some(BlocklistStatus { problem: Some(problem), .. }) => format!("Couldn’t download the list. {problem}"),
        Some(list) => format!("{} hosts", grouped(list.entries)),
        None if is_blocked => "Doorman is downloading the list".to_string(),
        None => "In every app".to_string(),
    };
    html! {
        span.app { strong { "Block ads and trackers" } small { (note) } }
        a.switch role="checkbox" aria-checked=(is_blocked) aria-label="Block ads and trackers"
            href={ "?ads=" (if is_blocked { "off" } else { "on" }) } {}
    }
}

fn icon(kind: &str, of: &str) -> String {
    format!("icon?{}", Serializer::new(String::new()).append_pair(kind, of).finish())
}
