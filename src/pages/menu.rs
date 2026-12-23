//! What opens below the door in the menu bar: the apps, with a switch for each. An app opens to show its sites, a
//! site to show its connections, and a connection to show what can be done with it.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::speed::{QUALITIES, speed_of};
use super::{Desktop, EVERYTHING, Listed, Pages, Query, brief, example, opposite, percent, problem_note, state, words};
use crate::{
    Action, Activity, App, AppPath, DataUse, Destination, End, Host, LimitUse, Moment, Period, ProfileName, Rule,
    Rules, Site, Speed, size,
};

/// The latest of an app's sites, and as many addresses without a name. The window has the others.
const SITES_SHOWN: usize = 12;

struct Entry<'a> {
    app: AppPath,
    today: u64,
    speed: u64,
    /// Without ports, the latest first.
    places: Vec<&'a Destination>,
}

struct Menu<'a> {
    rules: &'a Rules,
    listed: &'a Listed,
    now: Moment,
}

impl<D: Desktop> Pages<D> {
    pub(super) fn menu_page(&self, query: &Query) -> Html {
        let problem = self.change_from_menu(query).err();
        self.menu(problem).unwrap_or_else(|error| html! { main.menu { (problem_note(&error.to_string())) } })
    }

    /// Does at once what someone clicked.
    fn change_from_menu(&self, query: &Query) -> Result<(), String> {
        let error = |error: io::Error| error.to_string();
        let words = if let Some(rule) = query.get::<Rule>("rule") {
            Some(rule.words())
        } else if let Some(limit) = query.text("slow") {
            shell_words::split(limit).ok()
        } else if let (Some(app), Some(to), Some(number)) =
            (query.get::<App>("app"), query.get::<Destination>("to"), query.text("speed"))
        {
            Some(words(&[&"slow", &app, &to, &"to", &speed_of(number)?.number(), &"Mbit/s"]))
        } else if let Some(name) = query.get::<ProfileName>("use") {
            Some(vec!["profile".to_string(), name.to_string()])
        } else if let (Some(app), Some(wanted)) = (query.get::<App>("app"), query.get::<Action>("set")) {
            let profile = self.profiles.current().map_err(error)?;
            self.setting(&profile, &app, &EVERYTHING, Some(wanted))?
        } else {
            None
        };
        words.map_or(Ok(()), |words| self.desktop.change(&words))
    }

    fn menu(&self, problem: Option<String>) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let in_use = self.profiles.current()?;
        let rules = self.rules(&in_use)?;
        let activity = self.desktop.activity();
        let is_off = activity.is_none();
        let activity = activity.unwrap_or_default();
        let places: Vec<Destination> = activity.recent.iter().map(|recent| place(&recent.rule.destination)).collect();
        let entries = entries(&activity, &places);
        let apps: Vec<App> = entries.iter().map(|entry| App::At(entry.app.clone())).collect();
        let pairs = entries
            .iter()
            .zip(&apps)
            .flat_map(|(entry, app)| entry.places.iter().copied().chain([&EVERYTHING]).map(move |to| (app, to)));
        let listed = self.listed(pairs);
        let menu = Menu { rules: &rules, listed: &listed, now: self.desktop.now() };
        let (macos, others): (Vec<&Entry>, Vec<&Entry>) =
            entries.iter().partition(|entry| entry.app.is_part_of_macos());
        let today = activity.data.iter().map(|data| data.today).sum();
        let speed = activity.data.iter().map(|data| data.last_second).sum();
        Ok(html! {
            main.menu data-live {
                header {
                    details.profile data-key="profile" {
                        summary aria-label={ "Profile: " (in_use) } { (in_use) }
                        div {
                            @for profile in &profiles {
                                a aria-current=[profile.is_in_use.then_some("true")] href=(link("use", &profile.name.to_string())) { (profile.name) }
                            }
                        }
                    }
                    span.total { (size(today)) small { @if speed > 0 { (size(speed)) "/s" } @else { "today" } } }
                }
                @if is_off { (problem_note("Doorman is off, so every app can connect.")) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(limit) = &activity.limit { (usage(limit)) }
                @if !is_off && entries.is_empty() { p { "No app has connected yet." } }
                div.apps data-list { @for entry in others { (menu.app(entry)) } }
                @if !macos.is_empty() {
                    details.system data-key="macos" {
                        summary { "Parts of macOS" span.amount { (size(macos.iter().map(|entry| entry.today).sum())) } }
                        div.apps data-list { @for entry in macos { (menu.app(entry)) } }
                    }
                }
                footer { a href="open" { "Open Doorman…" } }
            }
        })
    }
}

/// Ports would only make the menu longer.
fn place(to: &Destination) -> Destination {
    Destination { host: to.host.clone(), port: None }
}

/// The app that has used the most today comes first.
fn entries<'a>(activity: &Activity, places: &'a [Destination]) -> Vec<Entry<'a>> {
    let mut entries = BTreeMap::<AppPath, Entry>::new();
    let new = |app: &AppPath| Entry { app: app.clone(), today: 0, speed: 0, places: Vec::new() };
    for DataUse { app, today, last_second, .. } in activity.data.iter().filter(|data| data.today > 0) {
        let entry = entries.entry(app.clone()).or_insert_with(|| new(app));
        (entry.today, entry.speed) = (*today, *last_second);
    }
    for (recent, place) in activity.recent.iter().zip(places) {
        let App::At(app) = &recent.rule.app else { continue };
        let entry = entries.entry(app.clone()).or_insert_with(|| new(app));
        if !entry.places.contains(&place) {
            entry.places.push(place);
        }
    }
    let mut entries: Vec<Entry> = entries.into_values().collect();
    entries.sort_by_key(|entry| Reverse(entry.today));
    entries
}

/// Puts the hosts of a site together, the latest first. Addresses without a name come on their own.
fn by_site<'a>(places: &[&'a Destination]) -> (Vec<(Site, Vec<&'a Destination>)>, Vec<&'a Destination>) {
    let (mut sites, mut addresses) = (Vec::<(Site, Vec<_>)>::new(), Vec::new());
    for &place in places {
        let Host::Name(host) = &place.host else {
            addresses.push(place);
            continue;
        };
        let site = Site::of(host);
        match sites.iter().position(|(other, _)| *other == site) {
            Some(index) => sites[index].1.push(place),
            None if sites.len() < SITES_SHOWN => sites.push((site, vec![place])),
            None => {}
        }
    }
    (sites, addresses)
}

impl Menu<'_> {
    fn app(&self, Entry { app: path, today, speed, places }: &Entry) -> Html {
        let app = App::At(path.clone());
        let state = state(self.rules, self.listed, &app, &EVERYTHING);
        let checked = match state {
            Some(Action::Allow) => "true",
            Some(Action::Block) => "false",
            None => "mixed",
        };
        let change = Serializer::new(String::new())
            .append_pair("app", path.as_str())
            .append_pair("set", &opposite(state).to_string())
            .finish();
        let icon = Serializer::new(String::new()).append_pair("app", path.as_str()).finish();
        let (sites, mut addresses) = by_site(places);
        addresses.truncate(SITES_SHOWN);
        html! {
            details data-key=(path) {
                summary title=(path) aria-label={ "Connections of " (path.name()) } {
                    img src={ "icon?" (icon) } alt="" width="28" height="28";
                    span.app { strong { (path.name()) } small { @if *today > 0 { (size(*today)) } @else { "No data today" } @if *speed > 0 { " · " (size(*speed)) "/s" } } }
                    a.switch role="checkbox" aria-checked=(checked) aria-label=(path.name()) href={ "?menu&" (change) } {}
                }
                @if places.is_empty() { p { "No connections lately." } }
                div data-list {
                    @for (site, places) in &sites { (self.site(&app, site, places)) }
                    @for to in &addresses { (self.connection(&app, to, false)) }
                }
            }
        }
    }

    fn site(&self, app: &App, site: &Site, places: &[&Destination]) -> Html {
        let is_blocked = |to: &&&Destination| state(self.rules, self.listed, app, to) == Some(Action::Block);
        let (count, blocked) = (places.len(), places.iter().filter(is_blocked).count());
        let icon = Serializer::new(String::new()).append_pair("site", site.home.as_str()).finish();
        html! {
            details.site data-key={ "site " (site.name) } {
                summary aria-label={ (site.name) ": " (count) @if count == 1 { " connection" } @else { " connections" } } {
                    img src={ "icon?" (icon) } alt="" width="18" height="18";
                    span { (site.name) }
                    @if blocked == count { small { "blocked" } } @else if blocked > 0 { small { (blocked) " of " (count) " blocked" } }
                }
                div data-list { @for to in places { (self.connection(app, to, count == 1)) } }
            }
        }
    }

    fn connection(&self, app: &App, to: &Destination, is_open: bool) -> Html {
        let is_blocked = state(self.rules, self.listed, app, to) == Some(Action::Block);
        let (action, verb) = if is_blocked { (Action::Allow, "Allow") } else { (Action::Block, "Block") };
        let rule = |app: &App, until| Rule { action, app: app.clone(), destination: to.clone(), until }.to_string();
        let limit = self.rules.speed_limits().find(|limit| limit.app == *app && limit.destination == *to);
        let speed = limit.map(|limit| limit.speed);
        let is_choice = |speed: &Speed| QUALITIES.iter().any(|(choice, _)| choice.parse() == Ok(*speed));
        let other_speed = speed.filter(|speed| !is_choice(speed)).map(Speed::number);
        let deciding = example(app, to).and_then(|connection| self.rules.deciding_rule(&connection));
        let end = deciding.and_then(|rule| rule.until).map(|end| format!(" until {}", brief(end, self.now)));
        let slow = |speed: &str| shell_words::join(["slow", &app.to_string(), &to.to_string()]) + " " + speed;
        html! {
            details.place open[is_open] data-key=(to) {
                summary aria-label=(to) { span.dot.blocked-dot[is_blocked] {} (to) @if is_blocked { small { "blocked" (end.unwrap_or_default()) } } @else if let Some(speed) = speed { small { (speed) } } }
                div.choices {
                    small { (verb) " it" }
                    div {
                        a href=(link("rule", &rule(app, None))) { "Always" }
                        a href=(link("rule", &rule(app, Some(End::At(self.now.in_an_hour()))))) { "For an hour" }
                        a href=(link("rule", &rule(app, Some(End::Quit)))) { "Until it quits" }
                        a href=(link("rule", &rule(app, Some(End::Restart)))) { "Until restart" }
                        a href=(link("rule", &rule(&App::Any, None))) { "For every app" }
                    }
                    @if !is_blocked {
                        small { "Speed, in Mbit/s" }
                        div {
                            a aria-pressed=(speed.is_none()) href=(link("slow", &slow("never"))) { "Full" }
                            @for (choice, _) in QUALITIES {
                                a aria-pressed=(choice.parse::<Speed>().ok() == speed) href=(link("slow", &slow(&format!("to {choice}")))) { (choice.trim_end_matches(" Mbit/s")) }
                            }
                            form {
                                input type="hidden" name="menu" value="";
                                input type="hidden" name="app" value=(app);
                                input type="hidden" name="to" value=(to);
                                input type="number" name="speed" min="0.01" max="100000" step="any" placeholder="Other" aria-label="Another speed" value=[&other_speed];
                            }
                        }
                    }
                }
            }
        }
    }
}

fn usage(LimitUse { used, limit }: &LimitUse) -> Html {
    let period = if limit.period == Period::Day { "today" } else { "this month" };
    html! {
        div.limit {
            span.bar { i style={ "width:" (percent(*used, limit.bytes).min(100)) "%" } {} }
            small { (size(*used)) " of " (size(limit.bytes)) " " (period) }
        }
    }
}

fn link(key: &str, value: &str) -> String {
    format!("?menu&{}", Serializer::new(String::new()).append_pair(key, value).finish())
}
