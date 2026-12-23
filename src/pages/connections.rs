//! The page with the log of connections, as a list or on a map.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::map;
use super::{Desktop, Page, Pages, Query, navigation, pause, problem_note};
use crate::blocklists::title;
use crate::{
    Action, AveragedOver, Connection, Country, Destination, Exported, Filter, Host, Profile, RulesFile, Signer,
    SpeedUnit, Summary, csv, question_for_ai, short_names, size,
};

impl<D: Desktop> Pages<D> {
    pub(super) fn connections_page(&self, selection: &Selection, export: Option<&str>) -> io::Result<Html> {
        /// More would make the page slow. The search finds the others.
        const LIMIT: usize = 300;
        let log = self.desktop.connections(selection.days);
        let is_off = log.is_none();
        let countries = self.desktop.countries();
        let exported = Exported::new(self.desktop.folder());
        let rules = RulesFile::new(self.profiles.file_in_use()).load()?;
        let are_blocked = |connections: &[Connection]| rules.block(connections, &self.desktop.listed(connections));
        let summaries = selection.filter.summarize(&log.unwrap_or_default(), countries, &exported, are_blocked);
        let question = question_for_ai(&summaries, countries, selection.filter.speed_over);
        let is_exported = match export {
            Some("copy") => {
                self.desktop.copy(&question);
                Ok(true)
            }
            Some("save") => {
                self.desktop.save("Doorman connections.csv", &csv(&summaries, countries, selection.filter.speed_over))
            }
            _ => Ok(false),
        };
        let is_exported = is_exported.and_then(|is_exported| {
            let result = if is_exported { exported.add(&summaries) } else { Ok(()) };
            result.map(|()| is_exported).map_err(|error| error.to_string())
        });
        let note = match export {
            Some("copy") => "Copied, together with a question. Paste it into a chat with an AI.",
            _ => "Saved.",
        };
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        Ok(html! {
            (navigation(&profiles, &Page::Connections))
            // The log of many days takes a while, and an export happens once.
            main data-live[selection.days == 1 && !selection.is_map && export.is_none()] {
                h1 { "Connections" }
                @if is_off { (problem_note("Doorman is off, so it can’t show them.")) }
                @match &is_exported {
                    Ok(true) => { p.note role="status" { (note) } }
                    Ok(false) => {}
                    Err(problem) => { (problem_note(problem)) }
                }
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
                    input type="search" name="search" value=(selection.filter.search) placeholder="Search programs and destinations";
                }
                div.options {
                    @for (label, is_on, other) in selection.options() {
                        label.option {
                            a.switch role="checkbox" aria-checked=(is_on) aria-label=(label) href=(other.address(None)) {}
                            (label)
                        }
                    }
                }
                @if let Some(country) = selection.filter.country {
                    p {
                        "Only connections to " (country.name()) ". "
                        a.quiet href=(selection.with(Filter { country: None, ..selection.filter.clone() }).address(None)) { "Show all countries" }
                    }
                }
                @if let Some(speed) = selection.filter.faster_than {
                    p {
                        "Only what was faster than " (selection.unit.limit(speed)) ". "
                        a.quiet href=(selection.with(Filter { faster_than: None, ..selection.filter.clone() }).address(None)) { "Show all speeds" }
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
                div.controls.speed-over {
                    form.faster {
                        @for (key, value) in selection.fields() {
                            @if key != "faster" { input type="hidden" name=(key) value=(value); }
                        }
                        label {
                            "Only above "
                            input type="number" name="faster" min="0.01" max="100000" step="any"
                                value=[selection.filter.faster_than.map(|speed| selection.unit.number(speed))];
                            " " (selection.unit)
                        }
                    }
                    span { "Speed in the fastest" }
                    div.kinds role="radiogroup" aria-label="Average over" {
                        @for speed_over in AveragedOver::choices() {
                            a role="radio" aria-checked=(speed_over == selection.filter.speed_over)
                                href=(selection.with(Filter { speed_over, ..selection.filter.clone() }).address(None)) { (speed_over) " s" }
                        }
                    }
                }
                table.connections {
                    thead { tr { th { "Program" } th { "Where to" } th.number { "Times" } th.number { "Data" } th.number { "Speed" } th.number { "Last" } } }
                    tbody data-list="sorted" {
                        @for summary in summaries.iter().take(LIMIT) {
                            (connection_row(summary, countries.find(summary.latest.address.ip()), selection, in_use))
                        }
                    }
                }
                @if summaries.len() > LIMIT { p { "The page shows the latest " (LIMIT) ". Search to find the others." } }
                }
            }
        })
    }
}

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
pub(super) struct Selection {
    days: u16,
    filter: Filter,
    unit: SpeedUnit,
    /// Shows a map instead of a list.
    is_map: bool,
}

impl Selection {
    pub(super) fn of(query: &Query, unit: SpeedUnit) -> Self {
        let filter = Filter {
            search: query.text("search").unwrap_or_default().trim().to_string(),
            country: query.get("country"),
            speed_over: query.get("over").unwrap_or_default(),
            faster_than: query.text("faster").and_then(|speed| unit.speed(speed).ok()),
            without_browsers: query.text("browsers") == Some("no"),
            without_blocked: query.text("blocked") == Some("no"),
            without_exported: query.text("exported") == Some("no"),
            by_domain: query.text("by") == Some("domain"),
        };
        Self { days: query.get("days").unwrap_or(1), filter, unit, is_map: query.text("view") == Some("map") }
    }

    fn with(&self, filter: Filter) -> Self {
        Self { filter, ..self.clone() }
    }

    /// The switches: what each does, whether it is on, and the selection with it the other way.
    fn options(&self) -> [(&'static str, bool, Self); 4] {
        let filter = &self.filter;
        let option = |label, is_on: bool, other| (label, is_on, self.with(other));
        [
            option(
                "Leave out web browsers",
                filter.without_browsers,
                Filter { without_browsers: !filter.without_browsers, ..filter.clone() },
            ),
            option(
                "Leave out what is blocked",
                filter.without_blocked,
                Filter { without_blocked: !filter.without_blocked, ..filter.clone() },
            ),
            option(
                "Leave out what you exported before",
                filter.without_exported,
                Filter { without_exported: !filter.without_exported, ..filter.clone() },
            ),
            option(
                "One line for each app and domain",
                filter.by_domain,
                Filter { by_domain: !filter.by_domain, ..filter.clone() },
            ),
        ]
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let Filter { search, country, speed_over, faster_than, without_browsers, .. } = &self.filter;
        let Filter { without_blocked, without_exported, by_domain, .. } = &self.filter;
        let mut fields = vec![("connections", String::new()), ("days", self.days.to_string())];
        fields.extend((!search.is_empty()).then(|| ("search", search.clone())));
        fields.extend(country.map(|country| ("country", country.to_string())));
        for (is_on, key, value) in [
            (*without_browsers, "browsers", "no"),
            (*without_blocked, "blocked", "no"),
            (*without_exported, "exported", "no"),
            (*by_domain, "by", "domain"),
            (self.is_map, "view", "map"),
        ] {
            fields.extend(is_on.then(|| (key, value.to_string())));
        }
        fields.extend((*speed_over != AveragedOver::default()).then(|| ("over", speed_over.to_string())));
        fields.extend(faster_than.map(|speed| ("faster", self.unit.number(speed))));
        fields
    }

    /// Leads to the list for one country.
    pub(super) fn list_of(&self, country: Country) -> String {
        let list = Self { is_map: false, ..self.clone() };
        list.with(Filter { country: Some(country), ..self.filter.clone() }).address(None)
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

fn connection_row(
    summary: &Summary,
    country: Option<Country>,
    selection: &Selection,
    in_use: Option<&Profile>,
) -> Html {
    let Summary { latest, place, ports, count, last, sent, received, top_speed, speed, .. } = summary;
    let unit = selection.unit;
    let [top_speed, speed] = [top_speed, speed].map(|speed| unit.text(speed.over(selection.filter.speed_over)));
    let unusual: Vec<String> = ports.iter().filter(|port| ![80, 443].contains(port)).map(u16::to_string).collect();
    let app = latest.program.bundle();
    let limit = in_use.filter(|_| latest.action == Action::Allow && top_speed.is_some());
    let limit = limit.map(|profile| pause::link(profile, &app, place, &selection.filter, unit));
    let is_one_place = matches!(place, Host::Name(_) | Host::Address(_));
    let key = format!("{} {} {} {place} {ports:?}", latest.action, latest.program, latest.started_by);
    html! {
        tr data-key=(key) {
            td {
                strong title=(latest.program) { (latest.program.name()) }
                @if !latest.started_by.is_empty() {
                    small title=(latest.started_by) { "started by " (short_names(&latest.started_by)) }
                }
                @if latest.signer == Some(Signer::Nobody) { small { "not signed" } }
            }
            td {
                (place) @if !unusual.is_empty() { ":" (unusual.join(", ")) }
                @if latest.action == Action::Block {
                    @let by = latest.list.as_ref().map(|list| format!(" by {}", title(list))).unwrap_or_default();
                    " " span.blocked { "Blocked" (by) }
                }
                @if !is_one_place { small { "such as " (Destination::of(&latest.connection()).host) } }
                @if latest.path.is_some() { small { (latest.url().unwrap_or_default()) } }
                @if let Some(country) = country { small { (country.name()) } }
            }
            td.number { (count) }
            td.number {
                @if *sent > 0 { "↑ " (size(*sent)) }
                @if *received > 0 { small { "↓ " (size(*received)) } }
            }
            td.number {
                @if let Some(top_speed) = top_speed { (top_speed) }
                @if let Some(speed) = speed { small { (speed) " now" } }
                @if let Some(limit) = &limit { a.quiet aria-label={ "Limit " (app.name()) " at " (place) } href=(limit) { "Limit…" } }
            }
            td.number { (format!("{:02}:{:02}", last.hour, last.minute)) @if selection.days > 1 { small { (last.day) } } }
        }
    }
}
