//! The part of a profile's page about large downloads, which get a site blocked for a while.

use std::collections::BTreeSet;

use maud::{Html, html};

use super::speed::speed_of;
use super::{EVERYTHING, Query};
use crate::{App, AppPath, AveragedOver, Destination, Filter, Host, Pause, PauseTime, Profile, Rules, SpeedUnit, size};

const TIMES: [&str; 6] = ["10 min", "30 min", "1 h", "2 h", "8 h", "24 h"];

/// Leads to the form, with this app and site filled in.
pub(super) fn link(profile: &Profile, app: &AppPath, site: &Host, filter: &Filter, unit: SpeedUnit) -> String {
    let above = filter.faster_than.map(|speed| unit.number(speed)).unwrap_or_default();
    let (site, over) = (site.to_string(), filter.speed_over.to_string());
    profile.link(&[("suggest", ""), ("app", app.as_str()), ("to", &site), ("above", &above), ("over", &over)])
        + "#downloads"
}

/// Leads to the form, with this site filled in.
pub(super) fn link_for_site(profile: &Profile, site: &Host) -> String {
    profile.link(&[("suggest", ""), ("to", &site.to_string())]) + "#downloads"
}

/// Does what someone has filled in.
pub(super) fn command(query: &Query, unit: SpeedUnit) -> Result<Vec<String>, String> {
    let app: App = query.get("app").ok_or("Choose an app.")?;
    let to = query.text("to").map(str::trim).filter(|to| !to.is_empty()).unwrap_or("*");
    let mistake = |_| format!("“{to}” isn’t a domain such as example.com or *.example.com.");
    let destination: Destination = to.parse().map_err(mistake)?;
    let speed = speed_of(query.text("above").unwrap_or_default(), unit)?;
    let over: AveragedOver = query.get("over").unwrap_or_default();
    let time: PauseTime = query.get("time").ok_or("Choose a time.")?;
    let mut words = vec!["pause".to_string(), app.to_string(), destination.to_string()];
    words.extend(format!("above {speed} over {over} s for {time}").split(' ').map(str::to_string));
    Ok(words)
}

/// The query can suggest what to fill in.
pub(super) fn section(
    profile: &Profile,
    rules: &Rules,
    mut apps: BTreeSet<App>,
    query: &Query,
    unit: SpeedUnit,
) -> Html {
    let suggested = |key: &str| query.text(key).filter(|text| query.has("suggest") && !text.is_empty());
    let suggested_app = suggested("app").and_then(|app| app.parse::<App>().ok());
    apps.extend(suggested_app.clone());
    let mut apps: Vec<App> = apps.into_iter().filter(|app| matches!(app, App::At(_))).collect();
    apps.sort_by_key(|app| app.name().to_lowercase());
    let suggested_over = suggested("over").and_then(|over| over.parse().ok()).unwrap_or_default();
    html! {
        h2.section id="downloads" { "Large downloads" }
        p { "When an app downloads faster than this, Doorman blocks the site for a while. Under " a.quiet href="?connections" { "Connections" } " you can see how fast each site was." }
        ul.networks { @for pause in rules.pauses() { (entry(profile, pause, unit)) } }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="pause" value="";
            select name="app" aria-label="App that downloads" {
                option value="*" { "Every app" }
                @for app in &apps { option value=(app) selected[suggested_app.as_ref() == Some(app)] { (app.name()) } }
            }
            input type="text" name="to" placeholder="any site, or *.example.com" aria-label="Site" value=[suggested("to")];
            label {
                "above "
                input.quantity type="number" name="above" required min="0.01" max="100000" step="any" placeholder="5" value=[suggested("above")];
                " " (unit)
            }
            select name="over" aria-label="Seconds of the average" {
                @for over in AveragedOver::choices() {
                    option value=(over) selected[over == suggested_over] { "over " (over) " seconds" }
                }
            }
            select name="time" aria-label="Time without the site" {
                @for time in TIMES { option value=(time) selected[time == "30 min"] { "then blocked for " (time) } }
            }
            button.button { "Save this limit" }
        }
    }
}

fn entry(profile: &Profile, Pause { app, destination, speed, over, time }: &Pause, unit: SpeedUnit) -> Html {
    let to = destination.to_string();
    let remove = [("unpause", ""), ("app", &app.to_string()), ("to", &to)];
    html! {
        li {
            span.app { strong { (app.name()) } small { @if *destination == EVERYTHING { "any site" } @else { (to) } } }
            span.amount {
                "above " (unit.limit(*speed)) " over " (over) " s"
                small { (size(speed.bits_per_second() / 8 * over.seconds())) " in " (over) " s, then blocked for " (time) }
            }
            a.quiet aria-label={ "Remove the pause for " (app.name()) } href=(profile.link(&remove)) { "Remove" }
        }
    }
}
