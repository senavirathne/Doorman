//! The part of a profile's page about its data limits.

use maud::{Html, html};

use super::Query;
use crate::{Host, Limit, LimitUse, Moment, NewLimit, Profile, Rules, size};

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

/// Those that this Mac uses now say how much of them is used.
pub(super) fn section(profile: &Profile, rules: &Rules, used: &[LimitUse], now: Moment) -> Html {
    let limits = rules.limits().filter(|(_, limit)| !limit.has_ended(now));
    let use_of = |site: &Host| used.iter().find(|usage| usage.site == *site);
    html! {
        h2.section { "Data limits" }
        p { "A limit counts from the moment you save it. Doorman warns you before it is reached, and then no app can connect any more. A limit for a site only stops this site." }
        ul.networks { @for (site, limit) in limits { (entry(profile, site, limit, use_of(site), now)) } }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input.quantity type="text" name="amount" required inputmode="decimal" placeholder="500" aria-label="Amount";
            select name="unit" aria-label="Unit" { @for name in ["MB", "GB"] { option { (name) } } }
            select name="period" aria-label="Time" {
                @for (name, title) in [("total", "in total"), ("day", "a day"), ("month", "a month")] { option value=(name) { (title) } }
            }
            label {
                "It ends after "
                input.quantity type="text" name="number" inputmode="numeric" placeholder="24" aria-label="Time until it ends";
            }
            select name="span" aria-label="Unit of the time" {
                @for (name, title) in [("h", "hours"), ("days", "days"), ("min", "minutes")] { option value=(name) { (title) } }
            }
            input type="text" name="site" placeholder="for everything, or youtube.com" aria-label="Only for this site";
            button.button { "Save this limit" }
        }
    }
}

fn entry(profile: &Profile, site: &Host, limit: &Limit, usage: Option<&LimitUse>, now: Moment) -> Html {
    let (name, address) = match site {
        Host::Any => ("Everything".to_string(), String::new()),
        site => (site.label(), site.to_string()),
    };
    let used = usage.map(|usage| format!("{} used {}", size(usage.used), usage.limit.span(now)));
    let end = limit.until.map(|end| format!("until {}", end.brief(now)));
    let note = [used, end].into_iter().flatten().collect::<Vec<_>>().join(", ");
    html! {
        li {
            span.app { strong { (name) } small { (note) } }
            @if let Some(LimitUse { used, limit, .. }) = usage { meter value=(used) max=(limit.bytes) high=(limit.bytes / 5 * 4) {} }
            span.amount { (limit.amount()) }
            a.quiet aria-label={ "Remove the limit for " (name) } href=(profile.link(&[("unlimit", &address)])) { "Remove" }
        }
    }
}
