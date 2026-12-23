//! The page about the data that the apps use.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;

use maud::{Html, html};

use super::{Desktop, Page, Pages, brief_time, mode_switch, navigation, percent, problem_note};
use crate::{Activity, AppPath, DataUse, Day, DayUse, Mode, size};

const DAYS_OF_HISTORY: u16 = 366;

impl<D: Desktop> Pages<D> {
    pub(super) fn data_page(&self, span: &str) -> io::Result<Html> {
        let (now, unit) = (self.desktop.now(), self.settings().speed_unit);
        let (today, span) = (now.day, Span::of(span, now.day));
        let is_live = matches!(span, Span::Session | Span::Today);
        let (is_off, apps, speed, chart, when) = if is_live {
            let activity = self.desktop.activity();
            let is_off = activity.is_none();
            let Activity { data, session, .. } = activity.unwrap_or_default();
            let speed: u64 = data.iter().map(|data| data.last_second).sum();
            let use_of = |DataUse { app, last_second, this_session, today, .. }| {
                (app, if span == Span::Session { this_session } else { today }, last_second)
            };
            let when = match (span, session) {
                (Span::Session, Some(start)) => Some(format!("since {}", brief_time(start, now))),
                (Span::Session, None) => None,
                _ => Some("today".to_string()),
            };
            (is_off, data.into_iter().map(use_of).collect(), Some(speed), None, when)
        } else {
            let history = self.desktop.data_history(DAYS_OF_HISTORY);
            let is_off = history.is_none();
            let history = history.unwrap_or_default();
            let mut sums = BTreeMap::<AppPath, u64>::new();
            for DayUse { app, bytes, .. } in history.iter().filter(|data| span.includes(data.day, today)) {
                *sums.entry(app.clone()).or_default() += bytes;
            }
            let apps = sums.into_iter().map(|(app, bytes)| (app, bytes, 0)).collect();
            (is_off, apps, None, Some(chart(&span.columns(&history, today))), Some("in total".to_string()))
        };
        let mut apps: Vec<(AppPath, u64, u64)> = apps;
        apps.retain(|(_, bytes, _)| *bytes > 0);
        apps.sort_by_key(|(_, bytes, _)| Reverse(*bytes));
        let (most, total) = (apps.first().map_or(0, |app| app.1), apps.iter().map(|app| app.1).sum());
        let profiles = self.profiles.list()?;
        let in_use = profiles.iter().find(|profile| profile.is_in_use);
        Ok(html! {
            (navigation(&profiles, &Page::Data))
            main data-live=[is_live.then(|| format!("?data={}", span.key()))] {
                h1 { (span.title()) }
                @if is_off { (problem_note("Doorman is off, so it can’t count.")) }
                div.kinds role="radiogroup" {
                    @for (choice, title) in [
                        (Span::Session, "Current session"), (Span::Today, "Today"),
                        (Span::month(today), "This month"), (Span::Year, "12 months"),
                    ] {
                        a role="radio" aria-checked=(choice == span) href={ "?data=" (choice.key()) } { (title) }
                    }
                }
                @if let Some(when) = when {
                    p.total { (size(total)) " " (when) @if let Some(speed) = speed { ", " (unit.text_or_zero(speed)) " now" } }
                } @else if !is_off { p.total { "This Mac hasn’t been on a network yet." } }
                @if let Some(chart) = &chart { (chart) }
                ul.data {
                    @for (app, bytes, speed) in &apps {
                        li {
                            @let link = in_use.map(|profile| profile.link(&[("app", app.as_str())]) + "#clicked");
                            a.app href=[link] { (app.name()) }
                            span.bar { i style={ "width:" (percent(*bytes, most)) "%" } {} }
                            span.amount { (size(*bytes)) }
                            @if is_live {
                                span.speed { @if let Some(speed) = unit.text(*speed) { (speed) } }
                            }
                        }
                    }
                }
                @if span == Span::Session {
                    p { "A session begins when this Mac connects to a network, such as when you plug in a dongle. It ends when this Mac disconnects." }
                }
                p { "This counts what your apps send and receive over the internet. It leaves out your own network, and what doesn’t use TCP, such as most calls." }
                (mode_switch(Mode::Advanced, false))
            }
        })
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
