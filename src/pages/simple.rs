//! The simple mode: what people need every day, in the menu and in the window. The other pages are the advanced mode.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::blocklists::grouped;
use super::overview::{Entry, Overview, PlaceEntry, SiteEntry, calls_icon, icon, is_high, marked, usage};
use super::speed::QUALITIES;
use super::terminal::undo;
use super::warnings::count;
use super::{
    Desktop, EVERYTHING, Pages, brief, example, mode_switch, opposite, percent, problem_note, quit_link, state, why,
};
use crate::data_use::CALLS;
use crate::{
    Action, App, BlocklistStatus, Destination, Limit, ListSource, ListsInUse, MenuData, Mode, Period, Profile, Purpose,
    Speed, Warning, size,
};

const AMOUNTS: [&str; 9] = ["100 MB", "250 MB", "500 MB", "1 GB", "2 GB", "5 GB", "10 GB", "20 GB", "50 GB"];
/// Most limits are for once, like a package of mobile data. The first one is for a new limit.
const TIMES: [(&str, &str); 8] = [
    ("for 24 h", "For 24 hours"),
    ("for 1 h", "For 1 hour"),
    ("for 3 h", "For 3 hours"),
    ("until midnight", "Until midnight"),
    ("for 7 days", "For 7 days"),
    ("for 30 days", "For 30 days"),
    ("a day", "Each day"),
    ("a month", "Each month"),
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
        let blocks_ads = lists.iter().any(|source| source.purpose() == Some(Purpose::Ads));
        let source = ListSource::Purpose(Purpose::Ads);
        let list = self.desktop.blocklists().into_iter().find(|list| list.source == source);
        let ads = ads(blocks_ads, list.as_ref());
        let changes = self.ai_changes("changes", "Changed by an AI", |change| undo("?", change))?;
        let warnings = self.known_warnings()?;
        self.overview(|overview| {
            Simple { overview, is_menu: false, clicked, problem }.window(&ads, &changes, &warnings)
        })
    }
}

impl Simple<'_> {
    pub(super) fn menu(&self) -> Html {
        html! {
            main.menu.simple {
                @if !self.overview.is_stopped() {
                    header {
                        (self.total())
                        div.scheduled {
                            (self.profiles())
                            @if let Some(until) = self.overview.until() { a.until href="open?schedule" { (until) } }
                        }
                    }
                }
                (self.notes())
                (self.apps())
                footer {
                    a href="open" { "Open Doorman…" }
                    (quit_link(true, "Quit…"))
                    (mode_switch(Mode::Simple, true))
                }
            }
        }
    }

    fn window(&self, ads: &Html, ai_changes: &Html, warnings: &[Warning]) -> Html {
        html! {
            main.simple {
                @if self.overview.is_stopped() {
                    h1 { "Doorman" }
                } @else {
                    @let until = self.overview.until();
                    header {
                        (self.total())
                        div.profiles {
                            "Profile" (self.profiles())
                            a.until href="?schedule" { (until.as_deref().unwrap_or("Schedule…")) }
                        }
                    }
                }
                (self.notes())
                (ai_changes)
                @if self.overview.off.is_none() { (self.parts(ads, warnings)) }
                p.more {
                    a.quiet href="?settings" { "Settings" }
                    a.quiet href="?about" { "About Doorman" }
                }
                (mode_switch(Mode::Simple, false))
            }
        }
    }

    /// What applies while a profile is in use.
    fn parts(&self, ads: &Html, warnings: &[Warning]) -> Html {
        html! {
            div.parts {
                section {
                    div.heading {
                        h2 { "Apps" }
                        @match warnings {
                            [] => {}
                            [warning] => { a.quiet href=(warning.address()) { "Review 1 warning" } }
                            _ => { a.quiet href="?warning" { "Review " (count(warnings.len(), "")) } }
                        }
                    }
                    (self.apps())
                }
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
                    }
                }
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
            @if let Some(off) = self.overview.off { (off.note(self.is_menu)) }
            @if let Some(problem) = &self.problem { (problem_note(problem)) }
            @for use_of_limit in &self.overview.limits {
                div.limit-use {
                    (usage(use_of_limit, self.overview.now))
                    @if let Some(limit) = self.limit().filter(|_| use_of_limit.part.is_everything()) {
                        a.quiet href=(self.address(&[("amount", &limit.size()), ("time", &limit.time())])) { (limit.size()) " more" }
                    }
                }
            }
        }
    }

    fn apps(&self) -> Html {
        let Overview { apps, macos, off, .. } = self.overview;
        let most = apps.iter().map(|entry| entry.bytes).max().unwrap_or_default().max(1);
        let macos: u64 = macos.iter().map(|entry| entry.bytes).sum();
        html! {
            @if off.is_none() && apps.is_empty() { p { "No app has connected yet." } }
            @if !apps.is_empty() { div.apps.card data-list { @for entry in apps { (self.app(entry, most)) } } }
            @if macos > 0 { p.macos { "Parts of macOS" span.amount { (size(macos)) } } }
        }
    }

    /// It opens to show its sites.
    fn app(&self, entry: &Entry, most: u64) -> Html {
        let Entry { app: path, bytes, sites, addresses, calls, is_trying, .. } = entry;
        let app = App::At(path.clone());
        let was_clicked = self.clicked.as_ref() == Some(&app);
        let state = |to: &Destination| state(self.overview.rules, self.overview.listed, &app, to);
        let is_on = |entry: &&SiteEntry| entry.hosts.iter().any(|place| state(&place.to) == Some(Action::Allow));
        let exceptions: Vec<&str> = match state(&EVERYTHING) {
            Some(Action::Block) => {
                let calls =
                    calls.iter().filter(|calls| state(&calls.to) == Some(Action::Allow)).map(|_| "calls and games");
                sites.iter().filter(is_on).map(|entry| entry.site.name.as_str()).chain(calls).collect()
            }
            _ => Vec::new(),
        };
        html! {
            details data-key=(path) open[was_clicked] id=[was_clicked.then_some("clicked")] {
                summary title=(path) aria-label={ "Sites of " (path.name()) } {
                    (marked(html! { img src=(icon("app", path.as_str())) alt="" width="28" height="28"; }, *is_trying))
                    span.app {
                        strong { (path.name()) }
                        // Either of them has the same place, so that nothing moves under the pointer.
                        span.share {
                            @if let Some(speed) = entry.high_speed(self.overview.settings.speed_unit) {
                                small.busy { (speed) }
                            } @else {
                                span.bar { i style={ "width:" (percent(*bytes, most)) "%" } {} }
                            }
                        }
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
                ul data-list {
                    @for site in sites { (self.site(&app, site)) }
                    @if let Some(calls) = calls { (self.calls(&app, calls)) }
                }
                @if sites.is_empty() && addresses.is_empty() && calls.is_none() {
                    p { "No sites lately." }
                } @else if !addresses.is_empty() {
                    p { @if !sites.is_empty() { "And " } (addresses.len()) @if addresses.len() == 1 { " address" } @else { " addresses" } " without a name" }
                }
            }
        }
    }

    fn calls(&self, app: &App, PlaceEntry { to, bytes, speed, is_trying }: &PlaceEntry) -> Html {
        let Overview { rules, listed, now, .. } = self.overview;
        let until = rules.find(app, to).filter(|rule| rule.action == Action::Block).and_then(|rule| rule.until);
        let place = [("app", app.to_string()), ("to", to.to_string())];
        html! {
            li data-key="calls" {
                (marked(calls_icon(), *is_trying))
                span.app { (CALLS) }
                @if let Some(end) = until { small { "blocked until " (brief(end, *now)) } }
                @if let Some(speed) = self.high_speed(*speed) { small.busy { (speed) } }
                @if *bytes > 0 { small.amount { (size(*bytes)) } }
                (self.switch(
                    &format!("{CALLS} of {}", app.name()),
                    state(rules, listed, app, to),
                    &place.each_ref().map(|(key, value)| (*key, value.as_str())),
                ))
            }
        }
    }

    /// Other speeds would only be a distraction here.
    fn high_speed(&self, speed: u64) -> Option<String> {
        self.overview.settings.speed_unit.text(speed).filter(|_| is_high(speed))
    }

    /// All of its hosts together.
    fn site(&self, app: &App, entry: &SiteEntry) -> Html {
        let SiteEntry { site, hosts } = entry;
        let Overview { rules, listed, now, .. } = self.overview;
        let states: Vec<_> = hosts.iter().map(|place| state(rules, listed, app, &place.to)).collect();
        let state = states[0].filter(|_| states.iter().all(|state| *state == states[0]));
        let blocked = hosts.iter().zip(&states).filter(|(_, state)| **state == Some(Action::Block));
        let blocked: Vec<_> = blocked.filter_map(|(place, _)| example(app, &place.to)).collect();
        let is_blocking = |connection| rules.deciding_rule(connection).filter(|rule| rule.action == Action::Block);
        let until = blocked.iter().find_map(|connection| is_blocking(connection)?.until);
        let on_list = blocked.iter().find(|connection| listed.contains_key(connection)).filter(|_| until.is_none());
        let why = on_list.map(|connection| {
            let to = Destination { port: None, ..Destination::of(connection) };
            format!("{}{}", if self.is_menu { "open" } else { "" }, why::link(&connection.app, &to))
        });
        let note = if let Some(end) = until {
            Some(format!("blocked until {}", brief(end, *now)))
        } else if on_list.is_some() {
            Some("on a blocklist".to_string())
        } else {
            (!blocked.is_empty() && blocked.len() < hosts.len()).then(|| "partly blocked".to_string())
        };
        let (label, home) = (format!("{} to {}", app.name(), site.name), site.home.as_str());
        html! {
            li data-key=(site.name) {
                (marked(html! { img src=(icon("site", home)) alt="" width="18" height="18" loading="lazy"; }, entry.is_trying()))
                span.app title=(site.name) { (site.name) }
                @if let Some(note) = note { small { (note) } }
                @if let Some(why) = why { small { a.quiet aria-label={ "Why is " (site.name) " blocked?" } href=(why) { "Why?" } } }
                @if let Some(speed) = self.high_speed(entry.speed()) { small.busy { (speed) } }
                @if entry.bytes() > 0 { small.amount { (size(entry.bytes())) } }
                (self.switch(&label, state, &[("app", &app.to_string()), ("site", home)]))
            }
        }
    }

    /// Without one, Doorman is off.
    fn profiles(&self) -> Html {
        let choice = |profile: &Profile| {
            let name = profile.name.to_string();
            Choice::new(&name, &name, profile.is_in_use)
        };
        let off = Choice::new("", "Off", !self.has_profile());
        self.list("use", "Profile", self.overview.profiles.iter().map(choice).chain([off]).collect())
    }

    fn has_profile(&self) -> bool {
        self.overview.profiles.iter().any(|profile| profile.is_in_use)
    }

    /// One for the videos of every site.
    fn qualities(&self) -> Html {
        let present = &self.overview.video_speed;
        let is_present = |speed: Option<Speed>| present.as_ref().is_ok_and(|present| *present == speed);
        let mut choices = vec![Choice::new("never", "Full", is_present(None))];
        choices.extend(QUALITIES.iter().rev().map(|(speed, quality, _)| {
            Choice::new(speed, &format!("About {quality}"), speed.parse().is_ok_and(|speed| is_present(Some(speed))))
        }));
        self.list("quality", "Video quality", with_present(choices, "", "As in the advanced mode"))
    }

    /// How much, and for how long. A new choice counts from now on.
    fn limits(&self) -> Html {
        let present = self.limit();
        let is_amount = |amount: &str| present.is_some_and(|limit| limit.size() == amount);
        let mut amounts = vec![Choice::new("none", "None", present.is_none())];
        amounts.extend(AMOUNTS.map(|amount| Choice::new(amount, amount, is_amount(amount))));
        let size = present.map(|limit| limit.size()).unwrap_or_default();
        html! {
            form.at-once {
                (select("amount", "Data limit", &with_present(amounts, &size, &size)))
                @if let Some(limit) = present {
                    @let time = limit.time();
                    @let times = TIMES.map(|(value, title)| Choice::new(value, title, value == time)).into();
                    (select("time", "Time of the limit", &with_present(times, &time, &self.time_title(&limit))))
                } @else {
                    input type="hidden" name="time" value=(TIMES[0].0);
                }
            }
        }
    }

    /// Of the profile in use.
    fn limit(&self) -> Option<Limit> {
        self.overview.profiles.iter().find(|profile| profile.is_in_use)?.limit
    }

    /// For one from the advanced mode, such as `Each day until 25 December 18:00`.
    fn time_title(&self, limit: &Limit) -> String {
        let end = limit.until.map(|end| format!("until {}", end.brief(self.overview.now)));
        let title = match limit.period {
            Period::Day => ["Each day".to_string(), end.unwrap_or_default()].join(" "),
            Period::Month => ["Each month".to_string(), end.unwrap_or_default()].join(" "),
            Period::Total => end.unwrap_or_default().replacen('u', "U", 1),
        };
        title.trim_end().to_string()
    }

    /// What someone chooses applies at once.
    fn list(&self, name: &str, label: &str, choices: Vec<Choice>) -> Html {
        html! {
            form.at-once {
                @if self.is_menu { input type="hidden" name="menu"; }
                (select(name, label, &choices))
            }
        }
    }

    fn switch(&self, label: &str, state: Option<Action>, place: &[(&str, &str)]) -> Html {
        let checked = match state {
            Some(Action::Allow) => "true",
            Some(Action::Block) => "false",
            None => "mixed",
        };
        let set = opposite(state).to_string();
        let address = self.address(&[place, &[("set", &set)]].concat());
        html! { a.switch role="checkbox" aria-checked=(checked) aria-label=(label) href=(address) {} }
    }

    /// Changes something, and shows the page again.
    fn address(&self, change: &[(&str, &str)]) -> String {
        let menu = self.is_menu.then_some(("menu", ""));
        format!("?{}", Serializer::new(String::new()).extend_pairs(menu).extend_pairs(change).finish())
    }
}

impl Choice {
    fn new(value: &str, title: &str, is_chosen: bool) -> Self {
        Self { value: value.to_string(), title: title.to_string(), is_chosen }
    }
}

fn select(name: &str, label: &str, choices: &[Choice]) -> Html {
    html! {
        select name=(name) aria-label=(label) {
            @for Choice { value, title, is_chosen } in choices { option value=(value) selected[*is_chosen] { (title) } }
        }
    }
}

/// Adds what is chosen if that is none of the choices.
fn with_present(mut choices: Vec<Choice>, value: &str, title: &str) -> Vec<Choice> {
    if !choices.iter().any(|choice| choice.is_chosen) {
        choices.push(Choice::new(value, title, true));
    }
    choices
}

fn ads(is_blocked: bool, list: Option<&BlocklistStatus>) -> Html {
    let note = match list.filter(|_| is_blocked) {
        Some(BlocklistStatus { problem: Some(problem), .. }) => format!("Couldn’t download the list. {problem}"),
        Some(list) if list.entries > 0 => format!("{} hosts", grouped(list.entries)),
        _ if is_blocked => "Doorman is downloading the list".to_string(),
        _ => "In every app".to_string(),
    };
    html! {
        span.app { strong { "Block ads and trackers" } small { (note) } }
        a.switch role="checkbox" aria-checked=(is_blocked) aria-label="Block ads and trackers"
            href={ "?ads=" (if is_blocked { "off" } else { "on" }) } {}
    }
}
