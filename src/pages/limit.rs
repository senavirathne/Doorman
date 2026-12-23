//! The part of a profile's page about its data limit.

use maud::{Html, html};

use super::Query;
use crate::{LimitUse, Moment, NewLimit, Period, Profile, size};

/// Does what someone has filled in. The first words are the amount, and the others say for how long.
pub(super) fn command(query: &Query) -> Result<Vec<String>, String> {
    let text = |key: &str| query.text(key).unwrap_or_default().trim();
    let (number, unit) = (text("amount"), text("unit"));
    let period = match text("period") {
        "total" => String::new(),
        period => format!(" a {period}"),
    };
    let time = format!("{} {}", text("number"), text("span"));
    let end = if text("number").is_empty() { String::new() } else { format!(" for {time}") };
    let is_limit = |text: &str| text.parse::<NewLimit>().is_ok();
    if !is_limit(&format!("{number} {unit} a day")) {
        return Err(format!("“{number}” isn’t an amount."));
    }
    if period.is_empty() && end.is_empty() {
        return Err("Say after how many hours or days it ends.".to_string());
    }
    let limit = format!("{number} {unit}{period}{end}");
    if is_limit(&limit) {
        Ok(limit.split(' ').map(str::to_string).collect())
    } else {
        Err(format!("“{time}” isn’t a time such as 24 h or 7 days."))
    }
}

pub(super) fn section(profile: &Profile, usage: Option<&LimitUse>, now: Moment) -> Html {
    let limit = profile.limit.filter(|limit| !limit.has_ended(now));
    let amount = limit.map(|limit| limit.size());
    let (number, unit) = amount.as_deref().and_then(|amount| amount.split_once(' ')).unzip();
    let duration = limit.and_then(|limit| limit.duration());
    let (time, span) = duration.as_deref().and_then(|time| time.split_once(' ')).unzip();
    let period = limit.map(|limit| limit.period);
    html! {
        h2.section { "Data limit" }
        p { "It counts from the moment you save it, on top of what you have already used. At the limit, apps can’t connect to the internet any more. Doorman warns you before." }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input.quantity type="text" name="amount" required inputmode="decimal" placeholder="500" aria-label="Amount" value=[number];
            select name="unit" aria-label="Unit" {
                @for name in ["MB", "GB"] { option selected[unit == Some(name)] { (name) } }
            }
            select name="period" aria-label="Time" {
                @for (name, title, choice) in [("total", "in total", Period::Total), ("day", "a day", Period::Day), ("month", "a month", Period::Month)] {
                    option value=(name) selected[period == Some(choice)] { (title) }
                }
            }
            label {
                "It ends after "
                input.quantity type="text" name="number" inputmode="numeric" placeholder="24" aria-label="Time until it ends" value=[time];
            }
            select name="span" aria-label="Unit of the time" {
                @for (name, title) in [("h", "hours"), ("days", "days"), ("min", "minutes")] {
                    option value=(name) selected[span == Some(name)] { (title) }
                }
            }
            button.button { "Save this limit" }
            @if limit.is_some() { a.quiet href=(profile.link(&[("unlimit", "")])) { "Remove this limit" } }
        }
        @if let Some(usage) = usage.filter(|_| limit.is_some()) { (in_use(usage, now)) }
    }
}

fn in_use(LimitUse { used, limit }: &LimitUse, now: Moment) -> Html {
    html! {
        p.usage {
            meter value=(used) max=(limit.bytes) high=(limit.bytes / 5 * 4) {}
            (size(*used)) " of " (size(limit.bytes)) " used " (limit.span(now))
            @if let Some(end) = limit.until { ", until " (end.brief(now)) }
        }
    }
}
