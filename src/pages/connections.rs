//! The page with the log of connections, as a list or on a map.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::map;
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, pause, problem_note};
use crate::blocklists::title;
use crate::calendar::duration;
use crate::{
    Action, AveragedOver, Column, Connection, Countries, Country, Destination, DownloadSpeed, Downloaded, Exported,
    Filter, Group, GroupBy, Host, Mode, Moment, OpenTimes, Order, Profile, RulesFile, Signer, Site, SpeedUnit, Summary,
    csv, group, question_for_ai, short_names, size,
};

impl<D: Desktop> Pages<D> {
    pub(super) fn connections_page(&self, selection: &Selection, export: Option<&str>) -> io::Result<Html> {
        /// More would make the page slow. The search finds the others.
        const LIMIT: usize = 300;
        const GROUPS: usize = 60;
        const LINES_OF_GROUP: usize = 20;
        let log = self.desktop.connections(selection.days);
        let is_off = log.is_none();
        let countries = self.desktop.countries();
        let exported = Exported::new(self.desktop.folder());
        let rules = RulesFile::new(self.profiles.file_in_use()).load()?;
        let are_blocked = |connections: &[Connection]| rules.block(connections, &self.desktop.listed(connections));
        let summaries = selection.filter.summarize(&log.unwrap_or_default(), countries, &exported, are_blocked);
        let question = question_for_ai(&summaries, countries, None);
        let is_exported = match export {
            Some("copy") => {
                self.desktop.copy(&question);
                Ok(true)
            }
            Some("save") => self.desktop.save("Doorman connections.csv", &csv(&summaries, countries, None)),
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
        let rows = |lines: &[Summary], limit: usize| {
            html! {
                tbody data-list="sorted" {
                    @for line in lines.iter().take(limit) {
                        (connection_row(line, countries, selection, in_use))
                    }
                }
            }
        };
        // The log of many days takes a while, and an export happens once.
        let is_live = selection.days == 1 && !selection.is_map && export.is_none();
        Ok(html! {
            (navigation(&profiles, &Page::Connections))
            main data-live=[is_live.then(|| selection.address(None))] {
                h1 { "Connections" }
                @if is_off { (problem_note("Doorman is off, so it can’t show them.")) }
                @match &is_exported {
                    Ok(true) => { p.note role="status" { (note) } }
                    Ok(false) => {}
                    Err(problem) => { (problem_note(problem)) }
                }
                @if let Some(problem) = selection.filter.problem() { (problem_note(&problem)) }
                div.controls {
                    div.kinds role="radiogroup" aria-label="Time" {
                        @for (days, title) in [(1, "Today"), (7, "7 days"), (30, "30 days")] {
                            a role="radio" aria-checked=(days == selection.days)
                                href=(Selection { days, ..selection.clone() }.address(None)) { (title) }
                        }
                    }
                    @if !selection.is_map { (selection.group_choice()) }
                    div.kinds role="radiogroup" aria-label="View" {
                        @for (is_map, title) in [(false, "List"), (true, "Map")] {
                            a role="radio" aria-checked=(is_map == selection.is_map)
                                href=(Selection { is_map, ..selection.clone() }.address(None)) { (title) }
                        }
                    }
                }
                form.search {
                    (selection.fields_but("search"))
                    @let placeholder = if selection.filter.is_regex { "Pattern, such as ^(ads|track)" } else { "Search for an app or a site" };
                    input type="search" name="search" value=(selection.filter.search) placeholder=(placeholder) aria-label="Search for an app or a site";
                }
                (selection.filters())
                @if let Some(country) = selection.filter.country {
                    p {
                        "Only connections to " (country.name()) ". "
                        a.quiet href=(selection.with(Filter { country: None, ..selection.filter.clone() }).address(None)) { "Show all countries" }
                    }
                }
                @if selection.is_map {
                    @if countries.is_empty() { (problem_note("The table of countries is missing. Install Doorman again.")) }
                    (map::map(&summaries, countries, selection))
                    p { "The country comes from public records about an address. For large services, it can be the company’s country rather than the server’s." }
                } @else {
                header {
                    p {
                        "An AI can tell you what looks unusual. The list says which sites you visited, so read it before you share it."
                        @if question.len() > 100_000 {
                            " It is long (" (size(question.len() as u64)) "). Filter it first, or save it as a file and attach that."
                        }
                    }
                    a.button href=(selection.address(Some("copy"))) { "Copy for an AI" }
                    a.button href=(selection.address(Some("save"))) { "Save as a file…" }
                }
                @if selection.filter.is_regex {
                    form #columns .at-once hidden { (selection.fields_but("in-")) }
                }
                table.connections {
                    thead {
                        tr {
                            (selection.title(Column::Program, "Program")) (selection.title(Column::Site, "Where to"))
                            (selection.title(Column::Country, "Country")) (selection.title(Column::Times, "Times"))
                            (selection.title(Column::Duration, "Duration")) (selection.title(Column::Data, "Data"))
                            (selection.title(Column::Speed, "Speed")) (selection.title(Column::Last, "Last"))
                        }
                        @if selection.filter.is_regex {
                            tr.searches { @for column in Column::ALL { th { (selection.column_search(column)) } } }
                        }
                    }
                    @if selection.group.is_none() { (rows(&summaries, LIMIT)) }
                }
                @if let Some(by) = selection.group {
                    @let groups = group(summaries.clone(), by, countries, &selection.filter);
                    @let lines_before = |index: usize| groups[..index].iter().map(|group| group.lines.len().min(LINES_OF_GROUP)).sum::<usize>();
                    div.groups data-list="sorted" {
                        @for (index, group) in groups.iter().take(GROUPS).enumerate() {
                            details.group data-key=(group.name) open[lines_before(index) < LIMIT] {
                                (group_summary(group, by, selection))
                                table.connections { (rows(&group.lines, LINES_OF_GROUP)) }
                                @if group.lines.len() > LINES_OF_GROUP { p { "And " (group.lines.len() - LINES_OF_GROUP) " more. Search to find them." } }
                            }
                        }
                    }
                    @if groups.len() > GROUPS { p { "And " (groups.len() - GROUPS) " more. Search to find them." } }
                } @else if summaries.len() > LIMIT {
                    p { "The page shows " (LIMIT) " of them. Search to find the others." }
                }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
pub(super) struct Selection {
    days: u16,
    filter: Filter,
    group: Option<GroupBy>,
    /// Shows a map instead of a list.
    is_map: bool,
}

impl Selection {
    pub(super) fn of(query: &Query, unit: SpeedUnit) -> Self {
        let (is_regex, group) = (query.text("regex") == Some("yes"), query.get("group"));
        let pattern = |column: Column| Some((column, query.text(field(column))?.trim().to_string()));
        let columns = Column::ALL.into_iter().filter_map(pattern).filter(|(_, pattern)| !pattern.is_empty()).collect();
        let filter = Filter {
            search: query.text("search").unwrap_or_default().trim().to_string(),
            is_regex,
            columns: if is_regex { columns } else { Vec::new() },
            speed_unit: unit,
            order: query.get("sort").unwrap_or_default(),
            country: query.get("country"),
            speed_over: None,
            faster_than: query.text("faster").and_then(|speed| unit.speed(speed).ok()),
            without_browsers: query.text("browsers") == Some("no"),
            without_blocked: query.text("blocked") == Some("no"),
            without_exported: query.text("exported") == Some("no"),
            by_domain: query.text("by") == Some("domain"),
            by_day: group == Some(GroupBy::Date),
        };
        Self { days: query.get("days").unwrap_or(1), filter, group, is_map: query.text("view") == Some("map") }
    }

    fn with(&self, filter: Filter) -> Self {
        Self { filter, ..self.clone() }
    }

    /// For a form that changes only the fields whose names begin with this.
    fn fields_but(&self, start: &str) -> Html {
        html! {
            @for (key, value) in self.fields() {
                @if !key.starts_with(start) { input type="hidden" name=(key) value=(value); }
            }
        }
    }

    fn group_choice(&self) -> Html {
        let choices = [
            (None, "None"),
            (Some(GroupBy::App), "App"),
            (Some(GroupBy::Site), "Site"),
            (Some(GroupBy::Country), "Country"),
            (Some(GroupBy::Date), "Date"),
            (Some(GroupBy::Decision), "Allowed or blocked"),
        ];
        html! {
            form.at-once {
                (self.fields_but("group"))
                label {
                    "Group by "
                    select name="group" aria-label="Group by" {
                        @for (group, title) in choices {
                            option value=(group.map(|group| group.to_string()).unwrap_or_default()) selected[group == self.group] { (title) }
                        }
                    }
                }
            }
        }
    }

    /// Open while one of them leaves something out.
    fn filters(&self) -> Html {
        let Filter { faster_than, speed_unit, is_regex, .. } = &self.filter;
        let options = self.options();
        let is_in_use = faster_than.is_some() || options.iter().any(|(_, is_on, _)| *is_on);
        html! {
            details.filters open[is_in_use] {
                summary { "Filters" }
                div.options {
                    @for (label, is_on, other) in options {
                        label.option {
                            a.switch role="checkbox" aria-checked=(is_on) aria-label=(label) href=(other.address(None)) {}
                            (label)
                        }
                    }
                    form.at-once {
                        (self.fields_but("faster"))
                        label {
                            "Only faster than "
                            input.quantity type="number" name="faster" min="0.01" max="100000" step="any"
                                value=[faster_than.map(|speed| speed_unit.number(speed))];
                            " " (speed_unit)
                        }
                    }
                }
                @if *is_regex {
                    p { "Such as ^(ads|track) for what begins with one of these, or !google for everything without it. The fields in the table search one column each." }
                }
            }
        }
    }

    /// The field for a regular expression about what a column shows. It belongs to the form before the table.
    fn column_search(&self, column: Column) -> Html {
        let pattern = self.filter.columns.iter().find(|(other, _)| *other == column).map(|(_, pattern)| pattern);
        html! {
            input type="search" form="columns" name=(field(column)) value=[pattern]
                aria-label={ "Regular expression for the column " (column) };
        }
    }

    /// The title of a column, which sorts by it. Another click sorts the other way round.
    fn title(&self, column: Column, title: &str) -> Html {
        let order = self.filter.order;
        let is_sorted = order.column == column;
        let next = Order { column, is_reversed: is_sorted && !order.is_reversed };
        let is_number = !matches!(column, Column::Program | Column::Site | Column::Country);
        let is_rising = is_number == order.is_reversed;
        html! {
            th.number[is_number] aria-sort=[is_sorted.then_some(if is_rising { "ascending" } else { "descending" })] {
                a aria-label={ "Sort by " (column) } href=(self.with(Filter { order: next, ..self.filter.clone() }).address(None)) {
                    (title) @if is_sorted { @if is_rising { " ▴" } @else { " ▾" } }
                }
            }
        }
    }

    /// The switches: what each does, whether it is on, and the selection with it the other way.
    fn options(&self) -> [(&'static str, bool, Self); 5] {
        let filter = &self.filter;
        let option = |label, is_on: bool, other| (label, is_on, self.with(other));
        [
            option(
                "Hide web browsers",
                filter.without_browsers,
                Filter { without_browsers: !filter.without_browsers, ..filter.clone() },
            ),
            option(
                "Hide what is blocked",
                filter.without_blocked,
                Filter { without_blocked: !filter.without_blocked, ..filter.clone() },
            ),
            option(
                "Hide what you exported before",
                filter.without_exported,
                Filter { without_exported: !filter.without_exported, ..filter.clone() },
            ),
            option(
                "One line for each app and domain",
                filter.by_domain,
                Filter { by_domain: !filter.by_domain, ..filter.clone() },
            ),
            option(
                "Search with patterns (regular expressions)",
                filter.is_regex,
                Filter { is_regex: !filter.is_regex, ..filter.clone() },
            ),
        ]
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let Filter { search, country, faster_than, without_browsers, .. } = &self.filter;
        let Filter { without_blocked, without_exported, by_domain, is_regex, columns, order, .. } = &self.filter;
        let mut fields = vec![("connections", String::new()), ("days", self.days.to_string())];
        fields.extend((!search.is_empty()).then(|| ("search", search.clone())));
        fields.extend(country.map(|country| ("country", country.to_string())));
        for (is_on, key, value) in [
            (*without_browsers, "browsers", "no"),
            (*without_blocked, "blocked", "no"),
            (*without_exported, "exported", "no"),
            (*by_domain, "by", "domain"),
            (*is_regex, "regex", "yes"),
            (self.is_map, "view", "map"),
        ] {
            fields.extend(is_on.then(|| (key, value.to_string())));
        }
        if *is_regex {
            fields.extend(columns.iter().map(|(column, pattern)| (field(*column), pattern.clone())));
        }
        fields.extend((*order != Order::default()).then(|| ("sort", order.to_string())));
        fields.extend(self.group.map(|group| ("group", group.to_string())));
        fields.extend(faster_than.map(|speed| ("faster", self.filter.speed_unit.number(speed))));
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

/// The name of a column's field for its regular expression.
fn field(column: Column) -> &'static str {
    match column {
        Column::Program => "in-program",
        Column::Site => "in-site",
        Column::Country => "in-country",
        Column::Times => "in-times",
        Column::Duration => "in-duration",
        Column::Data => "in-data",
        Column::Speed => "in-speed",
        Column::Last => "in-last",
    }
}

/// The sums of a group, below the titles of the columns.
fn group_summary(group: &Group, by: GroupBy, selection: &Selection) -> Html {
    let Group { name, lines, countries, count, open_times, sent, received, downloaded, speed, last, .. } = group;
    let latest = lines.first().map(|line| &line.latest);
    let icon = match by {
        GroupBy::App => latest.map(|latest| ("app", latest.program.bundle().to_string())),
        GroupBy::Site => latest.and_then(|latest| Some(("site", Site::of(latest.host.as_ref()?).home.to_string()))),
        GroupBy::Country | GroupBy::Date | GroupBy::Decision => None,
    };
    let icon = icon.map(|(kind, value)| Serializer::new(String::new()).append_pair(kind, &value).finish());
    html! {
        summary {
            span {
                @if let Some(icon) = icon { img src={ "icon?" (icon) } alt="" width="18" height="18" loading="lazy"; }
                strong { (name) }
                small { (lines.len()) @if lines.len() == 1 { " line" } @else { " lines" } }
            }
            span {
                @match countries.len() {
                    _ if by == GroupBy::Country => {}
                    0 => {}
                    1 => { (countries.first().copied().unwrap_or_default()) }
                    several => { (several) " countries" }
                }
            }
            span.number { (count) }
            span.number { (time_open(open_times, lines.iter().any(|line| line.is_open))) }
            span.number { (data(*sent, *received)) }
            span.number { (speeds(*downloaded, *speed, selection.filter.speed_unit)) }
            span.number { (time(*last, selection)) }
        }
    }
}

fn time_open(times: &OpenTimes, is_open: bool) -> Html {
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

/// The average of its downloads, and of the last seconds.
fn speeds(downloaded: Downloaded, now: DownloadSpeed, unit: SpeedUnit) -> Html {
    html! {
        @if let Some(average) = unit.text(downloaded.speed()) { (average) }
        @if let Some(now) = unit.text(now.over(AveragedOver::default())) { small { (now) " now" } }
    }
}

fn time(Moment { day, hour, minute, .. }: Moment, selection: &Selection) -> Html {
    html! { (format!("{hour:02}:{minute:02}")) @if selection.days > 1 { small { (day) } } }
}

fn connection_row(summary: &Summary, countries: &Countries, selection: &Selection, in_use: Option<&Profile>) -> Html {
    let Summary { latest, place, ports, count, last, open_times, sent, received, downloaded, speed, is_open, .. } =
        summary;
    let unit = selection.filter.speed_unit;
    let unusual: Vec<String> = ports.iter().filter(|port| ![80, 443].contains(port)).map(u16::to_string).collect();
    let app = latest.program.bundle();
    let limit = in_use.filter(|_| latest.action == Action::Allow && downloaded.speed() > 0);
    let limit = limit.map(|profile| pause::link(profile, &app, place, selection.filter.faster_than, unit));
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
            }
            td { (summary.country(countries).map(Country::name).unwrap_or_default()) }
            td.number { (count) }
            td.number { (time_open(open_times, *is_open)) }
            td.number { (data(*sent, *received)) }
            td.number {
                (speeds(*downloaded, *speed, unit))
                @if let Some(limit) = &limit { a.quiet aria-label={ "Limit " (app.name()) " at " (place) } href=(limit) { "Limit…" } }
            }
            td.number { (time(*last, selection)) }
        }
    }
}
