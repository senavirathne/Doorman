//! The data limit of the simple mode. People choose the amount and the duration together, and see what that means before
//! macOS asks.

use maud::{Html, html};

use super::simple::{Choice, select, with_present};
use super::{Query, page_address};
use crate::{Limit, Moment, NewLimit, Period, ProfileName};

const AMOUNTS: [&str; 9] = ["100 MB", "250 MB", "500 MB", "1 GB", "2 GB", "5 GB", "10 GB", "20 GB", "50 GB"];
const NO_LIMIT: &str = "none";
const DURATIONS: [(&str, &str); 8] = [
    ("for 1 h", "For 1 hour"),
    ("for 3 h", "For 3 hours"),
    ("for 24 h", "For 24 hours"),
    ("until midnight", "Until midnight"),
    ("for 7 days", "For 7 days"),
    ("for 30 days", "For 30 days"),
    ("a day", "Each day"),
    ("a month", "Each month"),
];
/// Like a package of mobile data.
const FIRST: (&str, &str) = ("1 GB", "for 24 h");

/// What someone has chosen, until they apply it or cancel.
pub(super) struct LimitEditor {
    amount: String,
    /// As in `for 24 h` or `a day`.
    time: String,
}

impl LimitEditor {
    /// None while nobody edits the limit. At first, the editor has the present one.
    pub(super) fn of(query: &Query, present: Option<&Limit>) -> Option<Self> {
        let (amount, time) =
            present.map_or((FIRST.0.to_string(), FIRST.1.to_string()), |limit| (limit.size(), limit.time()));
        let chosen = |key: &str, present: String| query.text(key).map_or(present, str::to_string);
        query.has("limit").then(|| Self { amount: chosen("amount", amount), time: chosen("time", time) })
    }

    pub(super) fn show(&self, profile: &ProfileName, present: Option<&Limit>, now: Moment) -> Html {
        let Self { amount, time } = self;
        let change = page_address([("amount", amount.as_str()), ("time", time)]);
        let has_amount = amount != NO_LIMIT;
        let is_same = present.is_some_and(|limit| (limit.size(), limit.time()) == (amount.clone(), time.clone()));
        let limit = format!("{amount} {time}").parse::<NewLimit>().ok().map(|limit| limit.starting(now));
        let mut amounts: Vec<Choice> = AMOUNTS.map(|size| Choice::new(size, size, size == amount)).into();
        amounts.push(Choice::new(NO_LIMIT, "No limit", !has_amount));
        let durations = DURATIONS.map(|(value, title)| Choice::new(value, title, value == time)).into();
        let duration = present.map(|limit| duration(limit, now)).unwrap_or_default();
        html! {
            strong { "Data limit" }
            small { "For every app in " (profile) }
            form.at-once {
                input type="hidden" name="limit";
                label { "Amount" (select("amount", "Amount", &with_present(amounts, amount, amount), true)) }
                @if has_amount {
                    label { "Duration" (select("time", "Duration", &with_present(durations, time, &duration), false)) }
                } @else {
                    input type="hidden" name="time" value=(time);
                }
            }
            div.preview aria-live="polite" {
                @match &limit {
                    Some(limit) => {
                        strong { (amount) " available from now" }
                        span { (limit.outlook(now)) }
                        p {
                            "The count starts at zero. "
                            @if present.is_some() { "What is left now isn’t added. " }
                            "At the limit, every app stops until it "
                            @match limit.period { Period::Total => { "ends." } _ => { "renews." } }
                        }
                    }
                    None => { strong { "No limit" } span { "Apps can use as much data as they want." } }
                }
            }
            div.buttons {
                a.button.cancel href="?" { "Cancel" }
                @if limit.is_some() {
                    a.button.main href=(change) { (if is_same { "Restart" } else { "Set" }) " " (amount) " limit…" }
                } @else if present.is_some() {
                    a.button.main href=(change) { "Remove the limit…" }
                }
            }
        }
    }
}

/// Such as `1 GB for 24 hours` or `500 MB each day`.
pub(super) fn label(limit: &Limit, now: Moment) -> String {
    let duration = duration(limit, now);
    let (first, rest) = duration.split_at(1);
    format!("{} {}{rest}", limit.size(), first.to_lowercase())
}

/// Such as `Each day` or `Until 25 December 18:00`.
fn duration(limit: &Limit, now: Moment) -> String {
    let time = limit.time();
    if let Some((_, title)) = DURATIONS.iter().find(|(value, _)| *value == time) {
        return title.to_string();
    }
    let end = limit.until.map(|end| format!("until {}", end.brief(now))).unwrap_or_default();
    match limit.period {
        Period::Day => format!("Each day {end}"),
        Period::Month => format!("Each month {end}"),
        Period::Total => end.replacen('u', "U", 1),
    }
}
