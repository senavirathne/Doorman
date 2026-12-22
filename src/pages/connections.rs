//! The page with the log of connections, as a list or on a map.

use std::collections::BTreeSet;
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::map;
use super::{Desktop, Page, Pages, Query, navigation, problem_note};
use crate::{
    Action, Countries, Country, Hostname, LoggedConnection, Signer, Summary, csv, is_browser, question_for_ai,
    short_names, size, summarize,
};

impl<D: Desktop> Pages<D> {
    pub(super) fn connections_page(&self, selection: &Selection, export: Option<&str>) -> io::Result<Html> {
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
}

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
pub(super) struct Selection {
    days: u16,
    search: String,
    without_browsers: bool,
    country: Option<Country>,
    /// Shows a map instead of a list.
    is_map: bool,
}

impl Selection {
    pub(super) fn of(query: &Query) -> Self {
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

    /// Leads to the list for one country.
    pub(super) fn list_of(&self, country: Country) -> String {
        Self { country: Some(country), is_map: false, ..self.clone() }.address(None)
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
