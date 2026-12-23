//! The page of a profile, with its apps and settings.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use maud::{Html, html};

use super::{
    DAYS, Desktop, EVERYTHING, KINDS, Listed, Page, Pages, Query, brief, explanation, mode_switch, navigation,
    opposite, pause, problem_note, speed, state, title,
};
use crate::{
    Action, Activity, App, DataUse, Destination, Kind, LimitUse, Mode, Moment, Network, Period, Profile, ProfileName,
    RecentConnection, Rules, size,
};

impl<D: Desktop> Pages<D> {
    pub(super) fn profile_page(
        &self,
        name: Option<ProfileName>,
        query: &Query,
        problem: Option<String>,
    ) -> io::Result<Html> {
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
        let places = |entry: &'_ Entry| -> Vec<(App, Destination)> {
            let destinations = entry.destinations.iter().cloned().chain([EVERYTHING]);
            destinations.map(|destination| (entry.app.clone(), destination)).collect()
        };
        let places: Vec<_> = entries.iter().flat_map(places).collect();
        let listed = self.listed(places.iter().map(|(app, destination)| (app, destination)));
        let (last_clicked, unit) = (query.get("app"), self.settings().speed_unit);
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
                (speed::section(shown, &rules, unit))
                (pause::section(shown, &rules, entries.iter().map(|entry| entry.app.clone()).collect(), query, unit))
                (limit_form(shown))
                @if let Some(usage) = activity.limit.filter(|_| shown.is_in_use) { (limit_use(&usage)) }
                @if profiles.len() > 1 { (self.automatic_use(shown, &profiles)) }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// When and where Doorman uses the profile by itself.
    pub(super) fn automatic_use(&self, profile: &Profile, profiles: &[Profile]) -> Html {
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
}

/// An app, with the destinations that rules or its latest connections name.
struct Entry {
    app: App,
    destinations: BTreeSet<Destination>,
}

/// Everything that the rules or the latest activity name, sorted by the apps' names.
fn entries(rules: &Rules, activity: &Activity) -> Vec<Entry> {
    let ruled = rules.iter().map(|rule| (rule.app.clone(), rule.destination.clone()));
    let recent = activity.recent.iter().take(30).map(|RecentConnection { rule, .. }| {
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
    listed: &'a Listed,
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
                @if *app != App::Any {
                    (self.switch(app, &EVERYTHING, name))
                    span.app { strong { (name) } @if let App::At(path) = app { small { (path) } } }
                    @if self.is_listed(app, &EVERYTHING) { span.until { "on a blocklist" } }
                    @if let Some(until) = self.rules.find(app, &EVERYTHING).and_then(|rule| rule.until) {
                        span.until { "until " (brief(until, self.now)) }
                    } @else {
                        @let action = opposite(state(self.rules, self.listed, app, &EVERYTHING));
                        @let title = if action == Action::Allow { "Allow" } else { "Block" };
                        a.quiet.brief aria-label={ (title) " " (name) " for an hour" }
                            href={ (self.address(app, &EVERYTHING, &action.to_string())) "&hour" } { (title) " for an hour" }
                    }
                    @if let Some(data) = self.data.iter().find(|data| App::At(data.app.clone()) == *app && data.today > 0) {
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
        let without_lists = state(self.rules, &Listed::default(), app, to);
        state(self.rules, self.listed, app, to) == blocked && without_lists != blocked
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
