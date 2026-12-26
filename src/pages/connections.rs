//! The page with the log of connections: as icons, in a list or in columns as in Finder, or on a map.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::map;
use super::table::LINES;
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note};
use crate::report::Lines;
use crate::{
    Action, Column, Connection, Countries, Country, Day, Days, Exported, Filter, GroupBy, Mode, Order, Profile,
    RulesFile, SpeedUnit, Summary, csv, size,
};

impl<D: Desktop> Pages<D> {
    /// None if the firewall is off.
    pub(super) fn found_lines(&self, selection: &Selection) -> io::Result<Option<Vec<Summary>>> {
        let by_day = selection.filter.by_day;
        let Some([past, today]) =
            self.past_and_today(&self.lines, selection.days, by_day, |log| Lines::of(log, by_day))
        else {
            return Ok(None);
        };
        let rules = RulesFile::new(self.profiles.file_in_use()).load()?;
        let are_blocked = |connections: &[Connection]| rules.block(connections, &self.desktop.listed(connections));
        let exported = Exported::new(self.desktop.folder());
        Ok(Some(selection.filter.select(past.with(today), self.desktop.countries(), &exported, are_blocked)))
    }

    pub(super) fn connections_page(&self, selection: &Selection, should_save: bool) -> io::Result<Html> {
        let (now, countries) = (self.desktop.now(), self.desktop.countries());
        let first = self.desktop.log_size().and_then(|log| log.first()).unwrap_or(now.day);
        let lines = self.found_lines(selection)?;
        let is_off = lines.is_none();
        let lines = lines.unwrap_or_default();
        let is_saved = if should_save { self.save(&selection.filter, &lines) } else { Ok(false) };
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        let address = selection.address(None);
        let found = Found { lines: &lines, countries, selection, address, in_use, today: now.day };
        Ok(html! {
            (navigation(&profiles, &Page::Connections))
            main.finder {
                h1 { "Connections" }
                @if is_off { (problem_note("Doorman is off, so it can’t show them.")) }
                @match &is_saved {
                    Ok(true) => { p.note role="status" { "Saved. The file says which sites you visited." } }
                    Ok(false) => {}
                    Err(problem) => { (problem_note(problem)) }
                }
                @if let Some(problem) = selection.filter.problem() { (problem_note(&problem)) }
                div.toolbar { (selection.time_choice(first, now.day)) (selection.view_choice()) (selection.search_field()) }
                @if let Days::Between(..) = selection.days { (selection.dates(first, now.day)) }
                div.arrange {
                    (selection.decision_choice()) (selection.group_choice()) (selection.order_choice()) (selection.filters())
                    @if let Some(usual) = selection.usual() {
                        a.button.reset title="Show everything in the usual order" href=(usual.address(None)) { "Reset" }
                    }
                }
                @if let Some(country) = selection.filter.country {
                    p {
                        "Only connections to " (country.name()) ". "
                        a.quiet href=(selection.with(Filter { country: None, ..selection.filter.clone() }).address(None)) { "Show all countries" }
                    }
                }
                @match selection.view {
                    View::Icons => (found.icons()),
                    View::List => (found.table()),
                    View::Columns => (found.columns()),
                    View::Map => {
                        @if countries.is_empty() { (problem_note("The table of countries is missing. Install Doorman again.")) }
                        (map::map(&lines, countries, selection))
                        p { "The countries come from public records. For a large company, this can be where the company is, and not its server." }
                    }
                }
                @if lines.is_empty() && !is_off { p { "There are no connections to show." } }
                footer.status {
                    p {
                        @if selection.view == View::List && selection.group.is_none() && lines.len() > LINES {
                            (LINES) " shown · " (lines.len()) " matching"
                        } @else {
                            (lines.len()) @if lines.len() == 1 { " line" } @else { " lines" }
                        }
                        ", ↓ " (size(lines.iter().map(|line| line.received).sum())) " downloaded, ↑ "
                        (size(lines.iter().map(|line| line.sent).sum())) " uploaded"
                    }
                    a.button href=(selection.address(Some("preview"))) { "Copy for an AI…" }
                    a.button href=(selection.address(Some("save"))) { "Save as a file…" }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

impl<D: Desktop> Pages<D> {
    /// Returns false if someone cancels.
    fn save(&self, filter: &Filter, lines: &[Summary]) -> Result<bool, String> {
        let table = csv(filter, lines, self.desktop.countries());
        let is_saved = self.desktop.save("Doorman connections.csv", &table)?;
        if is_saved {
            Exported::new(self.desktop.folder()).add(lines).map_err(|error| error.to_string())?;
        }
        Ok(is_saved)
    }
}

/// What the log has for a selection. Its views are in files of their own.
pub(super) struct Found<'a> {
    pub(super) lines: &'a [Summary],
    pub(super) countries: &'a Countries,
    pub(super) selection: &'a Selection,
    /// Of this selection.
    pub(super) address: String,
    pub(super) in_use: Option<&'a Profile>,
    pub(super) today: Day,
}

/// How the page shows the connections, as Finder shows files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    Icons,
    #[default]
    List,
    Columns,
    Map,
}

impl View {
    /// Each with its name, its key in an address, and the lines of its icon.
    const ALL: [(Self, &str, &str, &str); 4] = [
        (Self::Icons, "Icons", "icons", "M2 2h5v5H2zM9 2h5v5H9zM2 9h5v5H2zM9 9h5v5H9z"),
        (Self::List, "List", "list", "M2.5 4h.01M5.5 4H14M2.5 8h.01M5.5 8H14M2.5 12h.01M5.5 12H14"),
        (Self::Columns, "Columns", "columns", "M2 3h12v10H2zM6 3v10M10 3v10"),
        (Self::Map, "Map", "map", "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM2 8h12M8 2c4 4 4 8 0 12M8 2c-4 4-4 8 0 12"),
    ];

    fn of(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|(_, _, other, _)| *other == key).map(|(view, ..)| view)
    }

    fn key(self) -> &'static str {
        Self::ALL.into_iter().find(|(view, ..)| *view == self).map_or("", |(_, _, key, _)| key)
    }
}

/// The part of the log that the connections page shows and exports.
#[derive(Clone)]
pub(super) struct Selection {
    pub(super) days: Days,
    pub(super) filter: Filter,
    pub(super) group: Option<GroupBy>,
    pub(super) view: View,
    /// The names of what someone has opened as icons or in columns, from the top down.
    pub(super) path: Vec<String>,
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
            faster_than: query.text("faster").and_then(|speed| unit.speed(speed).ok()),
            without_browsers: query.text("browsers") == Some("no"),
            only: match query.text("only") {
                Some("allowed") => Some(Action::Allow),
                Some("blocked") => Some(Action::Block),
                _ => None,
            },
            without_exported: query.text("exported") == Some("no"),
            without_addresses: false,
            by_domain: query.text("by") == Some("domain"),
            by_day: group == Some(GroupBy::Date),
        };
        Self {
            days: days(query),
            filter,
            group,
            view: query.text("view").and_then(View::of).unwrap_or_default(),
            path: query.text("open").map(|path| path.lines().map(str::to_string).collect()).unwrap_or_default(),
        }
    }

    pub(super) fn with(&self, filter: Filter) -> Self {
        Self { filter, ..self.clone() }
    }

    /// Everything of the same time in the same view, in the usual order. None if this is that already.
    fn usual(&self) -> Option<Self> {
        let filter = Filter { speed_unit: self.filter.speed_unit, ..Filter::default() };
        let usual = Self { days: self.days, filter, group: None, view: self.view, path: Vec::new() };
        let without_path = Self { path: Vec::new(), ..self.clone() };
        (without_path.fields() != usual.fields()).then_some(usual)
    }

    /// For a form that changes only the fields whose names begin with this.
    pub(super) fn fields_but(&self, start: &str) -> Html {
        html! {
            @for (key, value) in self.fields() {
                @if !key.starts_with(start) { input type="hidden" name=(key) value=(value); }
            }
        }
    }

    /// `first` is where the log begins.
    fn time_choice(&self, first: Day, today: Day) -> Html {
        let choices = [(1, "Today"), (7, "7 days"), (30, "30 days")].map(|(number, title)| (Days::Last(number), title));
        let address = |days: Days| Self { days, ..self.clone() }.address(None);
        let is_other = !choices.iter().any(|(days, _)| *days == self.days);
        html! {
            div.kinds role="radiogroup" aria-label="Time" {
                @for (days, title) in choices {
                    a role="radio" aria-checked=(days == self.days) href=(address(days)) { (title) }
                }
                @let day = first.max(today.previous());
                @let days = if is_other { self.days } else { Days::between(day, day) };
                a role="radio" aria-checked=(is_other) href=(address(days)) { "Other days…" }
            }
        }
    }

    /// For any days that the log has. Only these are loaded.
    fn dates(&self, first: Day, today: Day) -> Html {
        let range = self.days.range(today);
        html! {
            form.at-once.dates {
                @for (key, value) in self.fields() {
                    @if !["from", "to"].contains(&key) { input type="hidden" name=(key) value=(value); }
                }
                label { "From " input type="date" name="from" required min=(first) max=(today) value=(range.start()); }
                label { "to " input type="date" name="to" required min=(first) max=(today) value=(range.end()); }
                small { "The log begins " (first.with_on(today)) "." }
            }
        }
    }

    /// Buttons with icons in a wide window, and a menu in a narrow one.
    fn view_choice(&self) -> Html {
        html! {
            div.kinds.views role="radiogroup" aria-label="View" {
                @for (view, title, _, icon) in View::ALL {
                    a role="radio" aria-checked=(view == self.view) aria-label=(title) title=(title) href=(self.seen_as(view).address(None)) {
                        svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" { path d=(icon) {} }
                    }
                }
            }
            form.at-once.view-menu {
                (self.fields_but("view"))
                select name="view" aria-label="View as" {
                    @for (view, title, key, _) in View::ALL { option value=(key) selected[view == self.view] { (title) } }
                }
            }
        }
    }

    /// A list and a map show everything, so nothing is open there.
    fn seen_as(&self, view: View) -> Self {
        let path = if matches!(view, View::Icons | View::Columns) { self.path.clone() } else { Vec::new() };
        Self { view, path, ..self.clone() }
    }

    fn search_field(&self) -> Html {
        let placeholder = if self.filter.is_regex { "Pattern, such as ^(ads|track)" } else { "Search" };
        html! {
            form.search {
                (self.fields_but("search"))
                input type="search" name="search" value=(self.filter.search) placeholder=(placeholder) aria-label="Search for an app or a site";
            }
        }
    }

    fn decision_choice(&self) -> Html {
        let choices = [("", "Everything"), ("allowed", "Only allowed"), ("blocked", "Only blocked")];
        let present = match self.filter.only {
            None => "",
            Some(Action::Allow) => "allowed",
            Some(Action::Block) => "blocked",
        };
        self.menu("Show", "only", &choices.map(|(value, title)| (value.to_string(), title)), present)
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
        let closed = Self { path: Vec::new(), ..self.clone() }; // the levels are others then
        let key = |group: Option<GroupBy>| group.map(|group| group.to_string()).unwrap_or_default();
        let choices = choices.map(|(group, title)| (key(group), title));
        html! { @if self.view != View::Map { (closed.menu("Group by", "group", &choices, &key(self.group))) } }
    }

    /// In a list, the titles of the columns do this. A narrow window has none.
    fn order_choice(&self) -> Html {
        let Order { column: present, is_reversed } = self.filter.order;
        let choices = [
            (Column::Last, "Last used"),
            (Column::Program, "Name"),
            (Column::Data, "Data"),
            (Column::Speed, "Max speed"),
            (Column::Duration, "Duration"),
            (Column::Times, "Times"),
            (Column::Site, "Where to"),
            (Column::Country, "Country"),
        ];
        let title = choices.iter().find(|(column, _)| *column == present).map_or("", |(_, title)| title);
        let reversed = format!("{title}, the other way round");
        let choices = choices.map(|(column, title)| (Order { column, is_reversed: false }.to_string(), title));
        let present = self.filter.order.to_string();
        let other = is_reversed.then(|| (present.clone(), reversed.as_str()));
        let choices: Vec<_> = choices.into_iter().chain(other).collect();
        html! {
            @match self.view {
                View::Map => {}
                View::List => { div.for-narrow { (self.menu("Sort by", "sort", &choices, &present)) } }
                View::Icons | View::Columns => (self.menu("Sort by", "sort", &choices, &present)),
            }
        }
    }

    /// A choice that applies at once.
    fn menu(&self, label: &str, field: &str, choices: &[(String, &str)], present: &str) -> Html {
        html! {
            form.at-once {
                (self.fields_but(field))
                label {
                    (label) " "
                    select name=(field) aria-label=(label) {
                        @for (value, title) in choices {
                            option value=(value) selected[value == present] { (title) }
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
    pub(super) fn column_search(&self, column: Column, title: &str) -> Html {
        let pattern = self.filter.columns.iter().find(|(other, _)| *other == column).map(|(_, pattern)| pattern);
        html! {
            input type="search" form="columns" name=(field(column)) value=[pattern] placeholder=(title)
                aria-label={ "Regular expression for the column " (column) };
        }
    }

    /// The title of a column, which sorts by it. Another click sorts the other way round.
    pub(super) fn title(&self, column: Column, title: &str) -> Html {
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
    fn options(&self) -> [(&'static str, bool, Self); 4] {
        let filter = &self.filter;
        let option = |label, is_on: bool, other| (label, is_on, self.with(other));
        [
            option(
                "Hide web browsers",
                filter.without_browsers,
                Filter { without_browsers: !filter.without_browsers, ..filter.clone() },
            ),
            option(
                "Hide what you exported before",
                filter.without_exported,
                Filter { without_exported: !filter.without_exported, ..filter.clone() },
            ),
            option(
                "One line for each app and site",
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
        let Filter { only, without_exported, by_domain, is_regex, columns, order, .. } = &self.filter;
        let mut fields = vec![("connections", String::new())];
        match self.days {
            Days::Last(number) => fields.push(("days", number.to_string())),
            Days::Between(first, last) => fields.extend([("from", first.to_string()), ("to", last.to_string())]),
        }
        fields.extend((!search.is_empty()).then(|| ("search", search.clone())));
        fields.extend(country.map(|country| ("country", country.to_string())));
        for (is_on, key, value) in [
            (*without_browsers, "browsers", "no"),
            (*only == Some(Action::Allow), "only", "allowed"),
            (*only == Some(Action::Block), "only", "blocked"),
            (*without_exported, "exported", "no"),
            (*by_domain, "by", "domain"),
            (*is_regex, "regex", "yes"),
        ] {
            fields.extend(is_on.then(|| (key, value.to_string())));
        }
        if *is_regex {
            fields.extend(columns.iter().map(|(column, pattern)| (field(*column), pattern.clone())));
        }
        fields.extend((self.view != View::default()).then(|| ("view", self.view.key().to_string())));
        fields.extend((!self.path.is_empty()).then(|| ("open", self.path.join("\n"))));
        fields.extend((*order != Order::default()).then(|| ("sort", order.to_string())));
        fields.extend(self.group.map(|group| ("group", group.to_string())));
        fields.extend(faster_than.map(|speed| ("faster", self.filter.speed_unit.number(speed))));
        fields
    }

    /// Leads to the list for one country.
    pub(super) fn list_of(&self, country: Country) -> String {
        self.seen_as(View::List).with(Filter { country: Some(country), ..self.filter.clone() }).address(None)
    }

    /// Leads to what is below these.
    pub(super) fn open(&self, path: Vec<String>) -> String {
        Self { path, ..self.clone() }.address(None)
    }

    pub(super) fn address(&self, export: Option<&str>) -> String {
        let mut query = Serializer::new(String::new());
        query.extend_pairs(self.fields());
        if let Some(export) = export {
            query.append_pair("do", export);
        }
        format!("?{}", query.finish())
    }
}

/// A single day needs only one of the dates.
fn days(query: &Query) -> Days {
    let day = |key| query.get::<Day>(key);
    match (day("from").or(day("to")), day("to").or(day("from"))) {
        (Some(first), Some(last)) => Days::between(first, last),
        _ => query.text("days").and_then(|days| days.parse().ok()).unwrap_or(Days::Last(1)),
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
