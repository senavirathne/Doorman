//! The page about the data that the apps use.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;

use maud::{Html, html};

use super::overview::{HOSTS_SHOWN, PlaceEntry, SiteEntry, by_site, calls, calls_icon, icon, is_high, places};
use super::{Desktop, Page, Pages, limit, mode_switch, navigation, pause, percent, problem_note};
use crate::data_use::CALLS;
use crate::{
    Activity, AppPath, DataUse, Day, DayUse, HeavyAddress, MenuData, Mode, Profile, Rules, SpeedUnit, for_this_system,
    size,
};

const DAYS_OF_HISTORY: u16 = 366;

impl<D: Desktop> Pages<D> {
    pub(super) fn data_page(&self, span: &str) -> io::Result<Html> {
        let (now, unit) = (self.desktop.now(), self.settings().speed_unit);
        let (today, span) = (now.day, Span::of(span, now.day));
        let is_live = matches!(span, Span::Session | Span::Today);
        let activity = self.desktop.activity();
        let mut is_off = activity.is_none();
        let activity = activity.unwrap_or_default();
        let (mut apps, speed, chart, when): (Vec<Row>, _, _, _) = if is_live {
            let speed: u64 = activity.data.iter().map(|data| data.speed).sum();
            let use_of = |data: &DataUse| Row {
                app: data.app.clone(),
                bytes: if span == Span::Session { data.this_session } else { data.today },
                speed: data.speed,
            };
            let when = match (span, activity.session) {
                (Span::Session, Some(start)) => Some(format!("since {}", start.brief(now))),
                (Span::Session, None) => None,
                _ => Some("today".to_string()),
            };
            (activity.data.iter().map(use_of).collect(), Some(speed), None, when)
        } else {
            let history = self.desktop.data_history(DAYS_OF_HISTORY);
            is_off = history.is_none();
            let history = history.unwrap_or_default();
            let mut sums = BTreeMap::<AppPath, u64>::new();
            for DayUse { app, bytes, .. } in history.iter().filter(|data| span.includes(data.day, today)) {
                *sums.entry(app.clone()).or_default() += bytes;
            }
            let apps = sums.into_iter().map(|(app, bytes)| Row { app, bytes, speed: 0 }).collect();
            (apps, None, Some(chart(&span.columns(&history, today))), Some("in total".to_string()))
        };
        apps.retain(|row| row.bytes > 0);
        apps.sort_by_key(|row| Reverse(row.bytes));
        let (most, total) = (apps.first().map_or(0, |row| row.bytes), apps.iter().map(|row| row.bytes).sum());
        let numbers = Numbers { unit, has_speeds: is_live };
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        let heavy = span.time_of_hosts(today).map(|time| self.heavy_addresses(&activity, time, false));
        let heavy = heavy.transpose()?.unwrap_or_default();
        Ok(html! {
            (navigation(&profiles, &Page::Data))
            main {
                h1 { (span.title()) }
                @if is_off || self.profiles.is_off() { (problem_note("Doorman is off, so it can’t count.")) }
                div.kinds role="radiogroup" {
                    @for (choice, title) in [
                        (Span::Session, "Current session"), (Span::Today, "Today"),
                        (Span::month(today), "This month"), (Span::Year, "12 months"),
                    ] {
                        a role="radio" aria-checked=(choice == span) href={ "?data=" (choice.key()) } { (title) }
                    }
                }
                @if let Some(when) = when {
                    p.total {
                        (size(total)) " " (when) @if let Some(speed) = speed { ", " (unit.text_or_zero(speed)) " now" }
                        @if span == Span::Session {
                            " " a.quiet aria-label="Reset the current session" href="?data=session&reset" { "Reset" }
                        }
                    }
                } @else if !is_off { p.total { (for_this_system("This Mac hasn’t been on a network yet.")) } }
                @if let Some(chart) = &chart { (chart) }
                ul.data data-list="sorted" {
                    @for row in &apps {
                        @let link = in_use.map(|profile| profile.link(&[("app", row.app.as_str())]) + "#clicked");
                        @let name = row.app.name();
                        li data-key=(row.app) {
                            @if let Some(time) = span.time_of_hosts(today) {
                                details {
                                    summary aria-label={ "Sites of " (name) } { span.app { (name) } (numbers.of(row, most)) }
                                    (numbers.sites(&activity, row, time))
                                    div.buttons {
                                        a.quiet href=[link] { "Change what " (name) " may do" }
                                        @if let Some(profile) = in_use {
                                            a.quiet aria-label={ "Limit the data of " (name) } href=(limit::link(profile, &row.app)) { "Limit its data…" }
                                        }
                                    }
                                }
                            } @else {
                                a.app href=[link] { (name) }
                                (numbers.of(row, most))
                            }
                        }
                    }
                }
                @if let (Some(profile), false) = (in_use, heavy.is_empty()) { (suggestions(profile, &heavy)) }
                @if span == Span::Session {
                    p { (for_this_system("A session lasts for as long as this Mac stays on the same network, such as that of a dongle.")) }
                }
                p { "This counts downloads, uploads, calls and games. Your own network isn’t part of it." }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

/// Streaming sites have a page of their own.
fn suggestions(profile: &Profile, heavy: &[HeavyAddress]) -> Html {
    html! {
        h2.section { "These use a lot" }
        p { "Give a site a limit, and Doorman stops its large downloads." }
        ul {
            @for HeavyAddress { site, host, bytes, .. } in heavy {
                li {
                    span.app { strong { (site) } small { (host) } }
                    span.amount { (size(*bytes)) }
                    a.quiet aria-label={ "Pause large downloads from " (host) } href=(pause::link_for_site(profile, host)) { "Pause large downloads…" }
                }
            }
        }
    }
}

/// An app, and what it has used in the time that the page is about.
struct Row {
    app: AppPath,
    bytes: u64,
    /// Right now.
    speed: u64,
}

/// How the page shows amounts, below each other.
struct Numbers {
    unit: SpeedUnit,
    has_speeds: bool,
}

impl Numbers {
    fn columns(&self, bytes: u64, speed: u64) -> Html {
        html! {
            span.amount { (size(bytes)) }
            @if self.has_speeds { span.speed.busy[is_high(speed)] { (self.unit.text(speed).unwrap_or_default()) } }
        }
    }

    fn of(&self, row: &Row, most: u64) -> Html {
        html! {
            span.bar { i style={ "width:" (percent(row.bytes, most)) "%" } {} }
            (self.columns(row.bytes, row.speed))
        }
    }

    /// Where an app has used its data. All of them together are as much as the app has used.
    fn sites(&self, activity: &Activity, app: &Row, time: MenuData) -> Html {
        let mut places = places(activity, &app.app, time);
        places.retain(|place| place.bytes > 0);
        let (sites, addresses) = by_site(places);
        let calls = calls(&Rules::default(), activity, &app.app, time).filter(|calls| calls.bytes > 0);
        let others = addresses.iter().map(|place| place.bytes).chain(calls.iter().map(|calls| calls.bytes));
        let shown: u64 = sites.iter().map(SiteEntry::bytes).chain(others).sum();
        let place = |PlaceEntry { to, bytes, speed, .. }: &PlaceEntry, class| {
            html! {
                li class=(class) data-key=(to) { span { (to) } (self.columns(*bytes, *speed)) }
            }
        };
        html! {
            ul data-list="sorted" {
                @for entry in &sites {
                    li data-key={ "site " (entry.site.name) } {
                        img src=(icon("site", entry.site.home.as_str())) alt="" width="18" height="18" loading="lazy";
                        span { (entry.site.name) }
                        (self.columns(entry.bytes(), entry.speed()))
                    }
                    @for host in entry.hosts.iter().take(HOSTS_SHOWN) { (place(host, "host")) }
                }
                @for address in &addresses { (place(address, "address")) }
                @if let Some(PlaceEntry { bytes, speed, .. }) = calls {
                    li data-key="calls" { (calls_icon()) span { (CALLS) } (self.columns(bytes, speed)) }
                }
                @if app.bytes > shown { li data-key="others" { span { "Others" } (self.columns(app.bytes - shown, 0)) } }
            }
        }
    }
}

/// What the data page adds up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    /// Since this Mac connected to its network.
    Session,
    Today,
    /// An earlier day.
    Day(Day),
    /// The month that this day is in.
    Month(Day),
    /// This month and the eleven before it.
    Year,
}

impl Span {
    fn of(key: &str, today: Day) -> Self {
        match key {
            "session" => Self::Session,
            "month" => Self::month(today),
            "year" => Self::Year,
            _ => match (key.parse(), format!("{key}-01").parse()) {
                (Ok(day), _) if day != today => Self::Day(day),
                (_, Ok(month)) => Self::Month(month),
                _ => Self::Today,
            },
        }
    }

    fn month(day: Day) -> Self {
        Self::Month(Day { day: 1, ..day })
    }

    /// `of` reads it.
    fn key(self) -> String {
        match self {
            Self::Session => "session".to_string(),
            Self::Today => String::new(),
            Self::Day(day) => day.to_string(),
            Self::Month(day) => format!("{:04}-{:02}", day.year, day.month),
            Self::Year => "year".to_string(),
        }
    }

    /// The firewall knows what each host has used in these.
    fn time_of_hosts(self, today: Day) -> Option<MenuData> {
        match self {
            Self::Session => Some(MenuData::Session),
            Self::Today => Some(MenuData::Today),
            _ if self == Self::month(today) => Some(MenuData::Month),
            _ => None,
        }
    }

    fn title(self) -> String {
        match self {
            Self::Session => "Current session".to_string(),
            Self::Today => "Data use".to_string(),
            Self::Day(day) => format!("{} {} {}", day.day, day.month_name(), day.year),
            Self::Month(day) => format!("{} {}", day.month_name(), day.year),
            Self::Year => "Last 12 months".to_string(),
        }
    }

    fn includes(self, day: Day, today: Day) -> bool {
        match self {
            Self::Session => false, // it isn't a matter of days
            Self::Today => day == today,
            Self::Day(this) => day == this,
            Self::Month(this) => (day.year, day.month) == (this.year, this.month),
            Self::Year => (day.year, day.month) > (today.year - 1, today.month),
        }
    }

    /// A day has the columns of its month, so that the days around it stay in reach.
    fn columns(self, history: &[DayUse], today: Day) -> Vec<Column> {
        let column = |span: Self, name: String, tick: String| {
            let days = history.iter().filter(|data| span.includes(data.day, today));
            Column { address: span.key(), name, tick, bytes: days.map(|data| data.bytes).sum(), is_shown: span == self }
        };
        match self {
            Self::Session | Self::Today => Vec::new(),
            Self::Year => {
                let months = (1..=12).map(|month| {
                    let year = if month > today.month { today.year - 1 } else { today.year };
                    Day { year, month, day: 1 }
                });
                let mut months: Vec<Day> = months.collect();
                months.sort();
                let column = |month: Day| {
                    let span = Self::Month(month);
                    column(span, span.title(), month.month_name()[..3].to_string())
                };
                months.into_iter().map(column).collect()
            }
            Self::Day(month) | Self::Month(month) => {
                let column = |day| {
                    let day = Day { day, ..month };
                    let tick = if day.day % 7 == 1 { day.day.to_string() } else { String::new() };
                    column(Self::Day(day), format!("{} {}", day.day, day.month_name()), tick)
                };
                (1..=month.end_of_month().day).map(column).collect()
            }
        }
    }
}

struct Column {
    /// Leads to the page for just this column.
    address: String,
    name: String,
    tick: String,
    bytes: u64,
    is_shown: bool,
}

/// Columns on one scale. Each says its amount to whoever points at it.
fn chart(columns: &[Column]) -> Html {
    let top = round_up(columns.iter().map(|column| column.bytes).max().unwrap_or_default());
    html! {
        figure aria-label="Data use over time" {
            div.scale { span { (round_size(top)) } span { (round_size(top / 2)) } }
            ol.columns {
                @for Column { address, name, tick, bytes, is_shown } in columns {
                    @let amount = if *bytes == 0 { "nothing".to_string() } else { size(*bytes) };
                    li {
                        a aria-current=[is_shown.then_some("true")] aria-label={ (name) ": " (amount) } href={ "?data=" (address) } {
                            i style={ "height:" (percent(*bytes, top)) "%" } {}
                            span.tip { strong { (amount) } " " (name) }
                        }
                        small { (tick) }
                    }
                }
            }
        }
    }
}

fn round_size(bytes: u64) -> String {
    size(bytes).replace(".00 ", " ").replace(".0 ", " ")
}

/// The next number that is easy to read: 1, 2 or 5 with zeros.
fn round_up(number: u64) -> u64 {
    let step = 10_u64.pow(number.max(1).ilog10());
    [1, 2, 5, 10].into_iter().map(|factor| factor * step).find(|round| *round >= number).unwrap_or(number)
}
