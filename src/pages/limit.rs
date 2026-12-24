//! The part of a profile's page about its data limits.

use maud::{Html, html};

use super::{Query, address_of, app_options};
use crate::{App, AppPath, Limit, LimitUse, Moment, NewLimit, Part, Profile, ProfileName, Rules, size};

/// Leads to the form, with this app filled in.
pub(super) fn link(profile: &Profile, app: &AppPath) -> String {
    profile.link(&[("limit", ""), ("app", app.as_str())]) + "#limits"
}

/// Does what someone has filled in.
pub(super) fn command(profile: &ProfileName, query: &Query) -> Result<Vec<String>, String> {
    let text = |key: &str| query.text(key).unwrap_or_default().trim();
    let part = Part { app: query.get("app").unwrap_or(App::Any), site: address_of(text("site"))?.host };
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
        Ok(words(profile, &part, &limit))
    } else {
        Err(format!("“{time}” isn’t a time such as 24 h or 7 days."))
    }
}

/// Takes the limit of this part away.
pub(super) fn removal(profile: &ProfileName, part: &Part) -> Vec<String> {
    words(profile, part, "none")
}

fn words(profile: &ProfileName, part: &Part, limit: &str) -> Vec<String> {
    let start = ["limit".to_string(), profile.to_string()];
    start.into_iter().chain(part.words()).chain(limit.split(' ').map(str::to_string)).collect()
}

/// Those that this Mac uses now say how much of them is used. The query can name an app to fill in.
pub(super) fn section(
    profile: &Profile,
    rules: &Rules,
    used: &[LimitUse],
    apps: &[&App],
    now: Moment,
    query: &Query,
) -> Html {
    let limits = rules.limits().filter(|(_, limit)| !limit.has_ended(now));
    let use_of = |part: &Part| used.iter().find(|usage| usage.part == *part);
    let suggested: Option<App> = query.get("app").filter(|_| query.has("limit"));
    html! {
        h2.section id="limits" { "Data limits" }
        p { "Doorman counts from now on and warns you in time. At the limit, no app can connect any more, and only calls and games go on. A limit for one app, or for one site with all its pages, stops only that." }
        ul.networks { @for (part, limit) in limits { (entry(profile, part, limit, use_of(part), now)) } }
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
            select name="app" aria-label="App with this limit" {
                option value="*" { "for every app" }
                (app_options(apps, suggested.as_ref()))
            }
            input type="text" name="site" placeholder="with any site, or youtube.com" aria-label="Only for this site";
            button.button { "Save this limit" }
        }
    }
}

fn entry(profile: &Profile, part: &Part, limit: &Limit, usage: Option<&LimitUse>, now: Moment) -> Html {
    let name = if part.is_everything() { "Everything".to_string() } else { part.label() };
    let used = usage.map(|usage| format!("{} used {}", size(usage.used), usage.limit.span(now)));
    let end = limit.until.map(|end| format!("until {}", end.brief(now)));
    let note = [used, end].into_iter().flatten().collect::<Vec<_>>().join(", ");
    html! {
        li {
            span.app { strong { (name) } small { (note) } }
            @if let Some(LimitUse { used, limit, .. }) = usage { meter value=(used) max=(limit.bytes) high=(limit.bytes / 5 * 4) {} }
            span.amount { (limit.amount()) }
            a.quiet aria-label={ "Remove the limit for " (name) } href=(profile.link(&[("unlimit", &part.to_string())])) { "Remove" }
        }
    }
}
