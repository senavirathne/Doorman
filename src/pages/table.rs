//! The connections in a list, with titles to sort by and in groups, as Finder shows files.

use std::net::IpAddr;

use maud::{Html, html};

use super::browse::icon;
use super::connections::Found;
use super::{pause, why};
use crate::blocklists::title;
use crate::calendar::duration;
use crate::{
    Action, Column, Country, Day, Destination, Downloaded, Group, GroupBy, Host, Moment, OpenTimes, SpeedUnit, Summary,
    group, short_names, size,
};

/// More would make the page slow. The search finds the others.
pub(super) const LINES: usize = 300;
const GROUPS: usize = 60;
const LINES_OF_GROUP: usize = 20;
const ADDRESSES: usize = 20;

const TITLES: [(Column, &str); 8] = [
    (Column::Program, "Program"),
    (Column::Site, "Where to"),
    (Column::Country, "Country"),
    (Column::Times, "Times"),
    (Column::Duration, "Duration"),
    (Column::Data, "Data"),
    (Column::Speed, "Max speed"),
    (Column::Last, "Last"),
];

impl Found<'_> {
    pub(super) fn table(&self) -> Html {
        html! {
            @if self.selection.filter.is_regex { form #columns hidden { (self.selection.fields_but("in-")) } }
            table.connections {
                thead {
                    tr { @for (column, title) in TITLES { (self.selection.title(column, title)) } }
                    @if self.selection.filter.is_regex {
                        tr.searches { @for (column, title) in TITLES { th { (self.selection.column_search(column, title)) } } }
                    }
                }
                @if self.selection.group.is_none() { (self.rows(self.lines, LINES)) }
            }
            @if let Some(by) = self.selection.group { (self.groups(by)) }
            @else if self.lines.len() > LINES { p { "The page shows " (LINES) " of them. Search to find the others." } }
        }
    }

    /// Each opens to show its lines.
    fn groups(&self, by: GroupBy) -> Html {
        let groups = group(self.lines.to_vec(), by, self.countries, &self.selection.filter);
        html! {
            div.groups data-list="sorted" {
                @for group in groups.iter().take(GROUPS) {
                    details.group data-key=(group.name) {
                        (self.heading(group, by))
                        table.connections { (self.rows(&group.lines, LINES_OF_GROUP)) }
                        @if group.lines.len() > LINES_OF_GROUP {
                            p { "And " (group.lines.len() - LINES_OF_GROUP) " more. Search to find them." }
                        }
                    }
                }
            }
            @if groups.len() > GROUPS { p { "And " (groups.len() - GROUPS) " more. Search to find them." } }
        }
    }

    /// The name of a group, and its sums below the titles of the columns.
    fn heading(&self, group: &Group, by: GroupBy) -> Html {
        let Group { name, lines, countries, count, open_times, sent, received, downloaded, speed, last, .. } = group;
        html! {
            summary {
                span {
                    (icon(group, by, 18))
                    strong { (name) }
                    small { (lines.len()) @if lines.len() == 1 { " line" } @else { " lines" } }
                }
                span data-title="Country" {
                    @match countries.len() {
                        0 => {}
                        _ if by == GroupBy::Country => {}
                        1 => { @for country in countries { (country) } }
                        several => { (several) " countries" }
                    }
                }
                span.number data-title="Times" { (count) }
                span.number data-title="Duration" { (time_open(open_times, lines.iter().any(|line| line.is_open))) }
                span.number data-title="Data" { (data(*sent, *received)) }
                span.number data-title="Max speed" { (speeds(*downloaded, *speed, self.selection.filter.speed_unit)) }
                span.number { (self.time(*last)) }
            }
        }
    }

    fn rows(&self, lines: &[Summary], limit: usize) -> Html {
        html! { tbody data-list="sorted" { @for line in lines.iter().take(limit) { (self.row(line)) } } }
    }

    fn row(&self, line: &Summary) -> Html {
        let Summary { latest, place, ports, count, last, open_times, sent, received, downloaded, speed, .. } = line;
        let unusual: Vec<String> = ports.iter().filter(|port| ![80, 443].contains(port)).map(u16::to_string).collect();
        let is_one_place = matches!(place, Host::Name(_) | Host::Address(_));
        let address = latest.address.ip();
        let (addresses, others) = match line.addresses.len() {
            0 | 1 => (address.to_string(), None),
            number => (format!("{address} and {} more", number - 1), Some(list(&line.addresses))),
        };
        let key = format!("{} {} {} {place} {ports:?}", latest.action, latest.program, latest.started_by);
        let app = latest.program.bundle();
        html! {
            tr data-key=(key) {
                td {
                    div.program {
                        img src=(super::overview::icon("app", app.as_str())) alt="" width="18" height="18" loading="lazy";
                        div {
                            strong title=(latest.program) { (app.name()) }
                            @if !latest.started_by.is_empty() {
                                small title=(latest.started_by) { "started by " (short_names(&latest.started_by)) }
                            }
                            @if let Some(reason) = line.signatures.unverified() { small { (reason.name()) } }
                        }
                    }
                }
                td {
                    (place) @if !unusual.is_empty() { ":" (unusual.join(", ")) }
                    @if latest.action == Action::Block {
                        @let by = latest.list.as_ref().map(|list| format!(" by {}", title(list))).unwrap_or_default();
                        @let to = latest.place();
                        " " a.blocked aria-label={ "Why was " (to) " blocked for " (app.name()) "?" } href=(why::link(&app, &to, Some(&self.address))) { "Blocked" (by) u { "Why?" } }
                    } @else {
                        " " span.allowed { "Allowed" }
                    }
                    @if !is_one_place { small title=[others] { "such as " (Destination::of(&latest.connection()).host) @if latest.host.is_some() { ", " (addresses) } } }
                    @else if latest.host.is_some() { small title=[others] { (addresses) } }
                    @if latest.path.is_some() { small { (latest.url().unwrap_or_default()) } }
                    details.more { summary aria-label={ "Details of " (app.name()) " at " (place) } { "Details" } }
                }
                td data-title="Country" { (line.country(self.countries).map(Country::name).unwrap_or_default()) }
                td.number data-title="Times" { (count) }
                td.number data-title="Duration" { (time_open(open_times, line.is_open)) }
                td.number data-title="Data" { (data(*sent, *received)) }
                td.number data-title="Max speed" {
                    (speeds(*downloaded, *speed, self.selection.filter.speed_unit))
                    @if let Some(limit) = self.limit(line) {
                        a.quiet aria-label={ "Pause large downloads of " (app.name()) " at " (place) } href=(limit) { "Pause large downloads…" }
                    }
                }
                td.number { (self.time(*last)) }
            }
        }
    }

    /// Leads to the form with a limit for these downloads. None without any.
    pub(super) fn limit(&self, line: &Summary) -> Option<String> {
        let Summary { latest, place, downloaded, .. } = line;
        let profile = self.in_use.filter(|_| latest.action == Action::Allow && downloaded.speed() > 0)?;
        Some(pause::link(profile, &latest.program.bundle(), place))
    }

    /// For the middle of a text.
    pub(super) fn time_in_text(&self, Moment { day, hour, minute, .. }: Moment) -> String {
        if self.selection.days.are_several() {
            format!("{} {hour:02}:{minute:02}", self.day(day))
        } else {
            format!("{hour:02}:{minute:02}")
        }
    }

    pub(super) fn time(&self, Moment { day, hour, minute, .. }: Moment) -> Html {
        html! { (format!("{hour:02}:{minute:02}")) @if self.selection.days.are_several() { small { (self.day(day)) } } }
    }

    /// Without the year if it is this one.
    fn day(&self, day: Day) -> String {
        if day.year == self.today.year { day.short() } else { format!("{} {}", day.short(), day.year) }
    }
}

/// Such as `1.2.3.4, 1.2.3.5`. A large service can have hundreds.
pub(super) fn list<'a>(addresses: impl IntoIterator<Item = &'a IpAddr>) -> String {
    addresses.into_iter().take(ADDRESSES).map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

pub(super) fn time_open(times: &OpenTimes, is_open: bool) -> Html {
    html! {
        @if let Some(seconds) = times.seconds() { (duration(seconds)) }
        @if is_open { small { "still open" } }
    }
}

fn data(sent: u64, received: u64) -> Html {
    html! {
        @if received > 0 { "↓ " (size(received)) }
        @if sent > 0 { small { "↑ " (size(sent)) } }
    }
}

/// The highest one of the downloads, and the one right now. Older versions have only recorded the average.
pub(super) fn speeds(downloaded: Downloaded, now: u64, unit: SpeedUnit) -> Html {
    html! {
        @if let Some(highest) = unit.text(downloaded.max_speed()) { (highest) }
        @if !downloaded.has_max_speed() { small { "on average" } }
        @if let Some(now) = unit.text(now) { small { (now) " now" } }
    }
}
