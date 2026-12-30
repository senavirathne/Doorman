//! What opens below the door in the menu bar in the advanced mode: the apps, with a switch for each. An app opens to show
//! its sites, a site to show its connections, and a connection to show what can be done with it.

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::{
    Entry, HOSTS_SHOWN, Overview, PlaceEntry, SiteEntry, blinking_dot, calls_icon, icon, is_high, marked, named, usage,
};
use super::speed::QUALITIES;
use super::{EVERYTHING, brief, decision, example, mode_switch, problem_note, protection_note, quit_link, state, why};
use crate::data_use::CALLS;
use crate::{Action, App, Connection, Destination, End, Host, Mode, OS, Rule, Speed, command_line, size};

impl Overview<'_> {
    pub(super) fn menu(&self, problem: Option<&str>) -> Html {
        let Overview { profiles, settings, now, off, protection, limits, bytes, speed, apps, macos, .. } = self;
        let (data, unit) = (settings.menu_data, settings.speed_unit);
        let in_use = profiles.iter().find(|profile| profile.is_in_use).map(|profile| profile.name.to_string());
        let in_use = in_use.as_deref().unwrap_or("Off");
        html! {
            main.menu {
                @if !self.is_stopped() {
                    header {
                        details.profile data-key="profile" {
                            summary aria-label={ "Profile: " (in_use) } { (in_use) }
                            div {
                                @for profile in *profiles {
                                    a aria-current=[profile.is_in_use.then_some("true")] href=(link("use", &profile.name.to_string())) { (profile.name) }
                                }
                                a.off aria-current=[(!profiles.iter().any(|profile| profile.is_in_use)).then_some("true")] href=(link("use", "")) { "Off" }
                                a.more href="open?schedule" { "Schedule…" }
                            }
                        }
                        @if let Some(until) = self.until() { a.until href="open?schedule" { (until) } }
                        @let other = data.next();
                        a.total href={ "?menu&menu-data=" (other) } aria-label={ "Show the data of " (other.when()) } {
                            (size(*bytes)) small { (data.when()) @if let Some(speed) = unit.text(*speed) { " · " (speed) } }
                        }
                    }
                }
                @if let Some(off) = off { (off.note(self.timetable, *now, true)) } @else { (protection_note(protection)) }
                @if let Some(problem) = problem { (problem_note(problem)) }
                @if let Some(answer) = self.answer_about_profile() { p.state { (answer) } }
                (self.other_answer())
                @for limit in limits { (usage(limit, *now)) }
                @if off.is_none() && apps.is_empty() && macos.is_empty() { p { "No app has connected yet." } }
                div.apps data-list { @for entry in apps { (self.app(entry)) } }
                @if !macos.is_empty() {
                    details.system data-key="macos" {
                        summary { "Parts of " (OS) span.amount { (size(macos.iter().map(|entry| entry.bytes).sum())) } }
                        div.apps data-list { @for entry in macos { (self.app(entry)) } }
                    }
                }
                footer {
                    a href="open" { "Open Doorman…" }
                    (quit_link(true, "Quit…"))
                    (mode_switch(Mode::Advanced, true))
                }
            }
        }
    }

    fn app(&self, entry: &Entry) -> Html {
        let Entry { app: path, bytes, speed, sites, addresses, calls, is_trying } = entry;
        let app = App::At(path.clone());
        let state = state(self.rules, self.listed, &app, &EVERYTHING);
        let (when, unit) = (self.settings.menu_data.when(), self.settings.speed_unit);
        html! {
            div.entry data-key=(path) {
                (decision(state, path.name(), &[("menu", ""), ("app", path.as_str())]))
                details {
                    summary title=(path) aria-label={ "Connections of " (path.name()) } {
                        (marked(html! { img src=(icon("app", path.as_str())) alt="" width="28" height="28"; }, *is_trying))
                        span.app {
                            strong { (path.name()) }
                            // Always one line, so that nothing moves under the pointer.
                            @let high_speed = entry.high_speed(unit);
                            @if let Some(answer) = self.answer_about(&app, &EVERYTHING, path.name()) { (answer) }
                            @else { small {
                                @if let Some(speed) = &high_speed { span.busy { (speed) } " · " }
                                @if *bytes > 0 { (size(*bytes)) " " } @else { "No data " } (when)
                                @if let Some(speed) = unit.text(*speed).filter(|_| high_speed.is_none()) { " · " (speed) }
                            } }
                        }
                    }
                    @if sites.is_empty() && addresses.is_empty() && calls.is_none() { p { "No connections lately." } }
                    div data-list {
                        (self.place(&app, "All connections", &whole(EVERYTHING), false))
                        @for site in sites { (self.site(&app, site)) }
                        @for place in addresses { (self.place(&app, &place.to.to_string(), place, false)) }
                        @if let Some(calls) = calls { (self.place(&app, CALLS, calls, false)) }
                    }
                }
            }
        }
    }

    fn site(&self, app: &App, entry: &SiteEntry) -> Html {
        let SiteEntry { site, hosts } = entry;
        let is_blocked = |place: &&PlaceEntry| state(self.rules, self.listed, app, &place.to) == Some(Action::Block);
        let (count, blocked) = (hosts.len(), hosts.iter().filter(is_blocked).count());
        let note = match blocked {
            0 => String::new(),
            _ if blocked == count => "blocked".to_string(),
            _ => format!("{blocked} of {count} blocked"),
        };
        html! {
            details.site data-key={ "site " (site.name) } {
                summary aria-label={ (site.name) ": " (count) @if count == 1 { " host" } @else { " hosts" } } {
                    @let icon = html! { img src=(icon("site", site.home.as_str())) alt="" width="18" height="18" loading="lazy"; };
                    (marked(icon, entry.is_trying()))
                    (named(&site.name, self.facts(&note, entry.bytes(), entry.speed())))
                }
                div data-list {
                    @let whole = whole(Destination { host: Host::Site(site.clone()), port: None });
                    (self.place(app, &format!("All of {}", site.name), &whole, false))
                    @for place in hosts.iter().take(HOSTS_SHOWN) { (self.place(app, &place.to.to_string(), place, count == 1)) }
                }
                @if count > HOSTS_SHOWN { p { "And " (count - HOSTS_SHOWN) " more hosts" } }
            }
        }
    }

    /// Such as `1 of 2 blocked · 68.0 MB · 8.0 Mbit/s`.
    fn facts(&self, note: &str, bytes: u64, speed: u64) -> Html {
        let speed_text = self.settings.speed_unit.text(speed);
        let facts = [Some(note.to_string()), (bytes > 0).then(|| size(bytes)), speed_text];
        let facts: Vec<String> = facts.into_iter().flatten().filter(|fact| !fact.is_empty()).collect();
        html! { @if !facts.is_empty() { small.busy[is_high(speed)] { (facts.join(" · ")) } } }
    }

    /// A host, a whole site, the calls or everything, with what someone can do about it: allow or block it, or change its
    /// speed.
    fn place(&self, app: &App, name: &str, place: &PlaceEntry, is_open: bool) -> Html {
        let PlaceEntry { to, bytes, speed: now, is_trying, .. } = place;
        let (is_everything, is_calls) = (*to == EVERYTHING, *to == Destination::CALLS);
        let label = if is_everything || is_calls { format!("{name} of {}", app.name()) } else { name.to_string() };
        let is_blocked = state(self.rules, self.listed, app, to) == Some(Action::Block);
        let (action, verb) = if is_blocked { (Action::Allow, "Allow") } else { (Action::Block, "Block") };
        let rule = |app: &App, until| Rule { action, app: app.clone(), destination: to.clone(), until }.to_string();
        let limit = self.rules.speed_limits().find(|limit| limit.app == *app && limit.destination == *to);
        let speed = limit.map(|limit| limit.speed);
        let is_choice = |speed: &Speed| QUALITIES.iter().any(|(choice, ..)| choice.parse() == Ok(*speed));
        let unit = self.settings.speed_unit;
        let other_speed = speed.filter(|speed| !is_choice(speed)).map(|speed| unit.number(speed));
        let connection = example(app, to);
        let deciding = connection.as_ref().and_then(|connection| self.rules.deciding_rule(connection));
        let end = deciding.and_then(|rule| rule.until);
        let is_covered = |connection: &Connection| self.rules.pauses().any(|pause| pause.includes(connection));
        let is_paused = is_blocked && matches!(end, Some(End::At(_))) && connection.as_ref().is_some_and(is_covered);
        let end = end.map(|end| format!(" until {}", brief(end, self.now)));
        let note = match speed {
            _ if is_blocked => format!("blocked{}", end.unwrap_or_default()),
            Some(speed) => format!("at most {}", unit.limit(speed)),
            None => String::new(),
        };
        let slow = |speed: &str| command_line::join(["slow", &app.to_string(), &to.to_string()]) + " " + speed;
        html! {
            details.place.calls[is_calls] open[is_open] data-key=(to) {
                summary aria-label=(label) {
                    @if is_calls { (marked(calls_icon(), *is_trying)) }
                    @else if *is_trying { (blinking_dot()) }
                    @else { span.dot.blocked-dot[is_blocked] {} }
                    (name)
                    // The row of the app says it for all of its connections.
                    @let who = if is_calls { label.clone() } else { format!("{name} in {}", app.name()) };
                    @if let Some(answer) = self.answer_about(app, to, &who).filter(|_| !is_everything) { (answer) }
                    @else { (self.facts(&note, *bytes, if note.is_empty() { *now } else { 0 })) }
                }
                div.choices {
                    small { @if is_paused { "Allow this large download" } @else { (verb) " it" } }
                    div {
                        @if !is_paused { a href=(link("rule", &rule(app, None))) { "Always" } }
                        a href=(link("rule", &rule(app, Some(End::At(self.now.in_an_hour()))))) { "For an hour" }
                        a href=(link("rule", &rule(app, Some(End::Quit)))) { "Until it quits" }
                        a href=(link("rule", &rule(app, Some(End::Restart)))) { "Until restart" }
                        @if !is_paused && !is_everything && !is_calls {
                            a href=(link("rule", &rule(&App::Any, None))) { "For every app" }
                        }
                    }
                    @if is_blocked && !is_everything && let App::At(app) = app {
                        a.quiet href={ "open" (why::link(app, to, None)) } { "Why is it blocked?" }
                    }
                    @if !is_blocked && !is_calls {
                        small { "Speed, in " (unit) }
                        div {
                            a aria-pressed=(speed.is_none()) href=(link("slow", &slow("never"))) { "Full" }
                            @for (choice, ..) in QUALITIES {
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

/// Everything of an app or of a site. The line above it has the numbers.
fn whole(to: Destination) -> PlaceEntry {
    PlaceEntry { to, bytes: 0, speed: 0, is_trying: false, was_blocked: false }
}

fn link(key: &str, value: &str) -> String {
    format!("?menu&{}", Serializer::new(String::new()).append_pair(key, value).finish())
}
