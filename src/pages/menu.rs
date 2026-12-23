//! What opens below the door in the menu bar in the advanced mode: the apps, with a switch for each. An app opens to show
//! its sites, a site to show its connections, and a connection to show what can be done with it.

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::{Entry, Overview, by_site, usage};
use super::speed::QUALITIES;
use super::{EVERYTHING, brief, example, mode_switch, opposite, problem_note, state};
use crate::{Action, App, Connection, Destination, End, Mode, Rule, Site, Speed, size};

impl Overview<'_> {
    pub(super) fn menu(&self, problem: Option<&str>) -> Html {
        let Overview { profiles, settings, now, is_off, limit, bytes, speed, apps, macos, .. } = self;
        let (data, unit) = (settings.menu_data, settings.speed_unit);
        let in_use = profiles.iter().find(|profile| profile.is_in_use).map(|profile| &profile.name);
        html! {
            main.menu data-live="?menu" {
                header {
                    details.profile data-key="profile" {
                        @if let Some(in_use) = in_use { summary aria-label={ "Profile: " (in_use) } { (in_use) } }
                        div {
                            @for profile in *profiles {
                                a aria-current=[profile.is_in_use.then_some("true")] href=(link("use", &profile.name.to_string())) { (profile.name) }
                            }
                        }
                    }
                    @let other = data.next();
                    a.total href={ "?menu&menu-data=" (other) } aria-label={ "Show the data of " (other.when()) } {
                        (size(*bytes)) small { (data.when()) @if let Some(speed) = unit.text(*speed) { " · " (speed) } }
                    }
                }
                @if *is_off { (problem_note("Doorman is off, so every app can connect.")) }
                @if let Some(problem) = problem { (problem_note(problem)) }
                @if let Some(limit) = limit { (usage(limit, *now)) }
                @if !is_off && apps.is_empty() && macos.is_empty() { p { "No app has connected yet." } }
                div.apps data-list { @for entry in apps { (self.app(entry)) } }
                @if !macos.is_empty() {
                    details.system data-key="macos" {
                        summary { "Parts of macOS" span.amount { (size(macos.iter().map(|entry| entry.bytes).sum())) } }
                        div.apps data-list { @for entry in macos { (self.app(entry)) } }
                    }
                }
                footer {
                    a href="open" { "Open Doorman…" }
                    (mode_switch(Mode::Advanced, true))
                }
            }
        }
    }

    fn app(&self, Entry { app: path, bytes, speed, places }: &Entry) -> Html {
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
        let (when, unit) = (self.settings.menu_data.when(), self.settings.speed_unit);
        let (sites, addresses) = by_site(places);
        html! {
            details data-key=(path) {
                summary title=(path) aria-label={ "Connections of " (path.name()) } {
                    img src={ "icon?" (icon) } alt="" width="28" height="28";
                    span.app { strong { (path.name()) } small { @if *bytes > 0 { (size(*bytes)) " " } @else { "No data " } (when) @if let Some(speed) = unit.text(*speed) { " · " (speed) } } }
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
                    img src={ "icon?" (icon) } alt="" width="18" height="18" loading="lazy";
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
        let unit = self.settings.speed_unit;
        let other_speed = speed.filter(|speed| !is_choice(speed)).map(|speed| unit.number(speed));
        let connection = example(app, to);
        let deciding = connection.as_ref().and_then(|connection| self.rules.deciding_rule(connection));
        let end = deciding.and_then(|rule| rule.until);
        let is_covered = |connection: &Connection| self.rules.pauses().any(|pause| pause.includes(connection));
        let is_paused = is_blocked && matches!(end, Some(End::At(_))) && connection.as_ref().is_some_and(is_covered);
        let end = end.map(|end| format!(" until {}", brief(end, self.now)));
        let slow = |speed: &str| shell_words::join(["slow", &app.to_string(), &to.to_string()]) + " " + speed;
        html! {
            details.place open[is_open] data-key=(to) {
                summary aria-label=(to) { span.dot.blocked-dot[is_blocked] {} (to) @if is_blocked { small { "blocked" (end.unwrap_or_default()) } } @else if let Some(speed) = speed { small { (unit.limit(speed)) } } }
                div.choices {
                    small { @if is_paused { "Allow this large download" } @else { (verb) " it" } }
                    div {
                        @if !is_paused { a href=(link("rule", &rule(app, None))) { "Always" } }
                        a href=(link("rule", &rule(app, Some(End::At(self.now.in_an_hour()))))) { "For an hour" }
                        a href=(link("rule", &rule(app, Some(End::Quit)))) { "Until it quits" }
                        a href=(link("rule", &rule(app, Some(End::Restart)))) { "Until restart" }
                        @if !is_paused { a href=(link("rule", &rule(&App::Any, None))) { "For every app" } }
                    }
                    @if !is_blocked {
                        small { "Speed, in " (unit) }
                        div {
                            a aria-pressed=(speed.is_none()) href=(link("slow", &slow("never"))) { "Full" }
                            @for (choice, _) in QUALITIES {
                                a aria-pressed=(choice.parse::<Speed>().ok() == speed) href=(link("slow", &slow(&format!("to {choice}")))) { (choice.parse().map(|speed| unit.limit(speed)).unwrap_or_default().trim_end_matches(&format!(" {unit}"))) }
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

fn link(key: &str, value: &str) -> String {
    format!("?menu&{}", Serializer::new(String::new()).append_pair(key, value).finish())
}
