//! The simple mode: what people need every day, in the menu and in the window. The other pages are the advanced mode.

use std::io;

use maud::{Html, html};

use super::answer::{Control, Fact};
use super::blocklists::grouped;
use super::limit_editor::{LimitEditor, label};
use super::overview::{
    Different, Entry, Overview, PlaceEntry, SiteEntry, calls_icon, icon, is_high, marked, named, usage,
};
use super::review::{Review, summary};
use super::speed::QUALITIES;
use super::terminal::undo;
use super::warnings::count;
use super::{
    Desktop, EVERYTHING, Pages, Query, brief, decision, example, in_use, mode_switch, percent, problem_note,
    protection_note, quit_link, schedule, state, why,
};
use crate::data_use::CALLS;
use crate::limit::Stage;
use crate::question::list_of;
use crate::{
    Action, App, BlocklistStatus, Destination, Host, Kind, Limit, ListSource, ListsInUse, MenuData, Mode, OS, Profile,
    Purpose, Speed, Warning, size,
};

/// What the simple menu and the simple window have in common.
pub(super) struct Simple<'a> {
    pub(super) overview: &'a Overview<'a>,
    pub(super) is_menu: bool,
    /// Its sites are open at first.
    pub(super) clicked: Option<App>,
    /// Of the data limit, while someone edits it.
    editor: Option<LimitEditor>,
    /// A site with exceptions, while someone looks at them.
    pub(super) review: Option<Review>,
    /// What went wrong with the last click.
    pub(super) problem: Option<String>,
}

/// One of the things to choose from.
pub(super) struct Choice {
    value: String,
    title: String,
    is_chosen: bool,
}

impl<D: Desktop> Pages<D> {
    pub(super) fn simple_window(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let lists = ListsInUse::new(self.profiles.file_in_use()).list()?;
        let blocks_ads = lists.iter().any(|source| source.purpose() == Some(Purpose::Ads));
        let source = ListSource::Purpose(Purpose::Ads);
        let list = self.desktop.blocklists().into_iter().find(|list| list.source == source);
        let state = if blocks_ads { "blocked" } else { "allowed" };
        let fact = Fact { who: "Ads and trackers", verb: "are", state };
        let answer = self.asked().and_then(|asked| asked.note(&Control::Ads, fact));
        let ads = ads(blocks_ads, list.as_ref(), answer);
        let changes = self.ai_changes("changes", "Changed by an AI", |change| undo("?", change))?;
        let warnings = self.known_warnings()?;
        self.overview(|overview| {
            let mut simple = Simple::new(overview, false, problem);
            simple.clicked = query.get("app");
            simple.editor = LimitEditor::of(query, simple.limit().as_ref());
            simple.review = Review::of(query);
            simple.window(&ads, &changes, &warnings)
        })
    }
}

impl<'a> Simple<'a> {
    pub(super) fn new(overview: &'a Overview<'a>, is_menu: bool, problem: Option<String>) -> Self {
        Self { overview, is_menu, clicked: None, editor: None, review: None, problem }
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
                @if let Some(answer) = self.overview.answer_about_profile() { p.state { (answer) } }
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
                (self.state())
                (self.notes())
                (ai_changes)
                @if self.overview.off.is_none() { (self.parts(ads, warnings)) }
                p.more {
                    a.quiet href="?settings" { "Settings" }
                    a.quiet href="?about" { "About Doorman" }
                }
                (mode_switch(Mode::Simple, false))
                (self.review_dialog())
            }
        }
    }

    /// Whether Doorman does something, and what comes next. While it is off, a note says that.
    fn state(&self) -> Html {
        let Overview { timetable, now, profiles, off, .. } = self.overview;
        if let Some(answer) = self.overview.answer_about_profile() {
            return html! { p.state { (answer) } };
        }
        let Some(profile) = self.profile_in_use().filter(|_| off.is_none()) else { return html! {} };
        let about_new = match profile.kind {
            Kind::BlockList => "New apps can connect.",
            Kind::AllowList => "New apps can’t connect.",
            Kind::Ask => "It asks you about new apps.",
        };
        // Until when the present one is planned stands next to it.
        let plan = schedule::state(&in_use(profiles), timetable, *now).filter(|_| self.overview.until().is_none());
        html! { p.state { "Doorman is on. " (about_new) @if let Some(plan) = plan { " " (plan) } } }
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
                            span.app { strong { "Video quality" } (self.quality_note()) }
                            (self.qualities())
                        }
                        (self.limit_row())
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
            @if let Some(off) = self.overview.off { (off.note(self.overview.timetable, self.overview.now, self.is_menu)) }
            @else { (protection_note(&self.overview.protection)) }
            @if !self.is_menu { (self.overview.icon_note) }
            @if let Some(problem) = &self.problem { (problem_note(problem)) }
            (self.overview.other_answer())
            @for use_of_limit in &self.overview.limits {
                div.limit-use {
                    (usage(use_of_limit, self.overview.now))
                    @if use_of_limit.part.is_everything() {
                        a.button href={ (if self.is_menu { "open" } else { "" }) "?limit" } {
                            @if use_of_limit.stage() == Stage::Reached { "Restart " (use_of_limit.limit.size()) " limit…" }
                            @else { "Edit limit…" }
                        }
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
            @if macos > 0 { p.macos { "Parts of " (OS) span.amount { (size(macos)) } } }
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
            div.entry data-key=(path) id=[was_clicked.then_some("clicked")] {
                (self.switch(path.name(), state(&EVERYTHING), &[("app", path.as_str())]))
                details open[was_clicked] {
                    summary title=(path) aria-label={ "Sites of " (path.name()) } {
                        (marked(html! { img src=(icon("app", path.as_str())) alt="" width="28" height="28"; }, *is_trying))
                        span.app {
                            strong { (path.name()) }
                            // Either of them has the same place, so that nothing moves under the pointer.
                            span.share {
                                @if let Some(answer) = self.overview.answer_about(&app, &EVERYTHING, path.name()) {
                                    (answer)
                                } @else if let Some(speed) = entry.high_speed(self.overview.settings.speed_unit) {
                                    small.busy { (speed) }
                                } @else {
                                    span.bar { i style={ "width:" (percent(*bytes, most)) "%" } {} }
                                }
                            }
                            @match exceptions[..] {
                                [] if state(&EVERYTHING).is_none() => { small { "Ask on next connection" } }
                                [] => {}
                                [one] => { small { "Off, except " (one) } }
                                [one, other] => { small { "Off, except " (one) " and " (other) } }
                                _ => { small { "Off, except " (exceptions.len()) " sites" } }
                            }
                        }
                        span.amount { @if *bytes > 0 { (size(*bytes)) } @else { "–" } }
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
    }

    fn calls(&self, app: &App, PlaceEntry { to, bytes, speed, is_trying, .. }: &PlaceEntry) -> Html {
        let Overview { rules, listed, now, .. } = self.overview;
        let until = rules.find(app, to).filter(|rule| rule.action == Action::Block).and_then(|rule| rule.until);
        let place = [("app", app.to_string()), ("to", to.to_string())];
        html! {
            li data-key="calls" {
                (marked(calls_icon(), *is_trying))
                @let label = format!("{CALLS} of {}", app.name());
                (named(CALLS, html! {
                    @if let Some(answer) = self.overview.answer_about(app, to, &label) { (answer) }
                    @else if let Some(end) = until { small { "blocked until " (brief(end, *now)) } }
                    (self.use_of(*speed, *bytes))
                }))
                (self.switch(
                    &label,
                    state(rules, listed, app, to),
                    &place.each_ref().map(|(key, value)| (*key, value.as_str())),
                ))
            }
        }
    }

    /// Other speeds than high ones would only be a distraction here.
    fn use_of(&self, speed: u64, bytes: u64) -> Html {
        let speed = self.overview.settings.speed_unit.text(speed).filter(|_| is_high(speed));
        html! {
            @if let Some(speed) = speed { small.busy { (speed) } }
            @if bytes > 0 { small.amount { (size(bytes)) } }
        }
    }

    /// All of its hosts together.
    fn site(&self, app: &App, entry: &SiteEntry) -> Html {
        let SiteEntry { site, .. } = entry;
        let Overview { rules, listed, now, .. } = self.overview;
        let addresses = self.addresses(app, site, &entry.destinations());
        let is_same = addresses.iter().all(|address| address.state == addresses[0].state);
        let blocked = addresses.iter().filter(|address| address.state == Some(Action::Block));
        let blocked: Vec<_> = blocked.filter_map(|address| example(app, &address.to)).collect();
        let is_blocking = |connection| rules.deciding_rule(connection).filter(|rule| rule.action == Action::Block);
        let until = blocked.iter().find_map(|connection| is_blocking(connection)?.until);
        let on_list = blocked.iter().find(|connection| listed.contains_key(connection)).filter(|_| until.is_none());
        // Without a try, the log has nothing that Doorman could explain.
        let mut tried =
            entry.hosts.iter().filter(|place| place.was_blocked).filter_map(|place| example(app, &place.to));
        let tried = tried.find(|connection| blocked.contains(connection));
        let why = on_list.cloned().or(tried).map(|connection| {
            let to = Destination { port: None, ..Destination::of(&connection) };
            let link = why::link(&connection.app, &to, (!self.is_menu).then_some("?"));
            format!("{}{link}", if self.is_menu { "open" } else { "" })
        });
        let note = if !is_same {
            Some(summary(&addresses))
        } else if let Some(end) = until {
            Some(format!("blocked until {}", brief(end, *now)))
        } else {
            on_list.map(|_| "on a blocklist".to_string())
        };
        let (label, home) = (format!("{} to {}", app.name(), site.name), site.home.as_str());
        html! {
            li data-key=(site.name) {
                (marked(html! { img src=(icon("site", home)) alt="" width="18" height="18" loading="lazy"; }, entry.is_trying()))
                @let whole = Destination { host: Host::Site(site.clone()), port: None };
                @let answer = self.overview.answer_about(app, &whole, &format!("{} in {}", site.name, app.name()));
                (named(&site.name, html! {
                    @if let Some(answer) = answer { (answer) }
                    @else if let Some(note) = note { small { (note) } }
                    @if let Some(why) = why { small { a.quiet aria-label={ "Why is " (site.name) " blocked?" } href=(why) { "Why?" } } }
                    (self.use_of(entry.speed(), entry.bytes()))
                }))
                @if is_same {
                    (self.switch(&label, addresses[0].state, &[("app", &app.to_string()), ("site", home)]))
                } @else {
                    a.button.review aria-label={ "Review " (label) }
                        href={ (if self.is_menu { "open" } else { "" }) (Review::address(app, site)) } { "Review…" }
                }
            }
        }
    }

    /// Without one, Doorman is off.
    fn profiles(&self) -> Html {
        let choice = |profile: &Profile| {
            let name = profile.name.to_string();
            Choice::new(&name, &name, profile.is_in_use)
        };
        let off = Choice::new("", "Off", self.profile_in_use().is_none());
        self.list("use", "Profile", self.overview.profiles.iter().map(choice).chain([off]).collect())
    }

    fn profile_in_use(&self) -> Option<&Profile> {
        self.overview.profiles.iter().find(|profile| profile.is_in_use)
    }

    /// Which speeds a choice replaces.
    fn quality_note(&self) -> Html {
        let unit = self.overview.settings.speed_unit;
        let state = match &self.overview.video_speed {
            Ok(None) => "in full quality".to_string(),
            Ok(Some(speed)) => format!("at most {}", unit.limit(*speed)),
            Err(_) => "at different speeds".to_string(),
        };
        let note = match &self.overview.video_speed {
            Ok(_) => "On streaming sites".to_string(),
            Err(Different(sites)) => {
                let (who, own, them) = match sites.len() {
                    1 => (format!("{} has", sites[0]), "its", "it"),
                    2 => (format!("{} have", list_of(sites)), "their", "them"),
                    several => (format!("{several} sites have"), "their", "them"),
                };
                format!("{who} a speed of {own} own. A choice here replaces {them}.")
            }
        };
        let fact = Fact { who: "Videos", verb: "are", state: &state };
        self.answer(&Control::Quality, fact).unwrap_or(html! { small { (note) } })
    }

    /// What has become of the last click, if that was on this.
    fn answer(&self, about: &Control, fact: Fact) -> Option<Html> {
        self.overview.asked.as_ref()?.note(about, fact)
    }

    /// One for the videos of every site.
    fn qualities(&self) -> Html {
        let present = &self.overview.video_speed;
        let is_present = |speed: Option<Speed>| present.as_ref().is_ok_and(|present| *present == speed);
        let unit = self.overview.settings.speed_unit;
        let (value, title) = match present {
            Ok(Some(speed)) => (speed.to_string(), format!("At most {}", unit.limit(*speed))),
            _ => (String::new(), "Different speeds".to_string()),
        };
        let mut choices = vec![Choice::new("never", "Full", is_present(None))];
        choices.extend(QUALITIES.iter().rev().map(|(speed, quality, _)| {
            Choice::new(speed, &format!("About {quality}"), speed.parse().is_ok_and(|speed| is_present(Some(speed))))
        }));
        self.list("quality", "Video quality", with_present(choices, &value, &title))
    }

    /// Instead of the row, someone can see the editor.
    fn limit_row(&self) -> Html {
        let (limit, now) = (self.limit(), self.overview.now);
        let label = limit.map(|limit| label(&limit, now));
        let state = label.as_ref().map_or("unlimited".to_string(), |label| format!("limited to {label}"));
        let fact = Fact { who: "Data use", verb: "is", state: &state };
        html! {
            @if let (Some(editor), Some(profile)) = (&self.editor, self.profile_in_use()) {
                li.editor { (editor.show(&profile.name, limit.as_ref(), now)) }
            } @else {
                li {
                    span.app {
                        strong { "Data limit" }
                        @if let Some(answer) = self.answer(&Control::Limit, fact) { (answer) }
                        @else { small { (label.as_deref().unwrap_or("Then every app stops")) } }
                    }
                    a.button aria-label=[limit.map(|_| "Edit the data limit…")] href="?limit" {
                        @if limit.is_some() { "Edit…" } @else { "Set a limit…" }
                    }
                }
            }
        }
    }

    fn limit(&self) -> Option<Limit> {
        self.profile_in_use()?.limit
    }

    /// What someone chooses applies at once.
    fn list(&self, name: &str, label: &str, choices: Vec<Choice>) -> Html {
        html! {
            form.at-once {
                @if self.is_menu { input type="hidden" name="menu"; }
                (select(name, label, &choices, false))
            }
        }
    }

    /// Changes something, and shows the page again.
    fn switch(&self, label: &str, state: Option<Action>, place: &[(&str, &str)]) -> Html {
        let menu: &[(&str, &str)] = if self.is_menu { &[("menu", "")] } else { &[] };
        decision(state, label, &[menu, place].concat())
    }
}

impl Choice {
    pub(super) fn new(value: &str, title: &str, is_chosen: bool) -> Self {
        Self { value: value.to_string(), title: title.to_string(), is_chosen }
    }
}

pub(super) fn select(name: &str, label: &str, choices: &[Choice], is_first: bool) -> Html {
    html! {
        select name=(name) aria-label=(label) autofocus[is_first] {
            @for Choice { value, title, is_chosen } in choices { option value=(value) selected[*is_chosen] { (title) } }
        }
    }
}

/// Adds what is chosen if that is none of the choices.
pub(super) fn with_present(mut choices: Vec<Choice>, value: &str, title: &str) -> Vec<Choice> {
    if !choices.iter().any(|choice| choice.is_chosen) {
        choices.push(Choice::new(value, title, true));
    }
    choices
}

fn ads(is_blocked: bool, list: Option<&BlocklistStatus>, answer: Option<Html>) -> Html {
    let note = match list.filter(|_| is_blocked) {
        Some(BlocklistStatus { problem: Some(problem), .. }) => format!("Couldn’t download the list. {problem}"),
        Some(list) if list.entries > 0 => format!("{} hosts", grouped(list.entries)),
        _ if is_blocked => "Doorman is downloading the list".to_string(),
        _ => "In every app".to_string(),
    };
    html! {
        span.app {
            strong { "Block ads and trackers" }
            @if let Some(answer) = answer { (answer) } @else { small { (note) } }
        }
        a.switch role="checkbox" aria-checked=(is_blocked) aria-label="Block ads and trackers"
            href={ "?ads=" (if is_blocked { "off" } else { "on" }) } {}
    }
}
