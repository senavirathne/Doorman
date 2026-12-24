//! The part of a profile's page about large downloads, which get a site blocked for a while.

use std::collections::BTreeSet;

use maud::{Html, html};

use super::{Query, address_of, place_name};
use crate::{App, AppPath, Host, Pause, PauseTime, Profile, Rules, size};

const TIMES: [&str; 6] = ["10 min", "30 min", "1 h", "2 h", "8 h", "24 h"];
/// Over the seconds of a size, this is as much. A video in a low quality stays below it, and so does a slow connection.
const SPEED: &str = "1.34 Mbit/s";
/// Each with its seconds, and what has such a size.
const SIZES: [(u64, &str, &str); 3] = [
    (30, "5 MB", "such as short videos"),
    (120, "20 MB", "such as long videos"),
    (600, "100 MB", "such as films and updates"),
];

/// Leads to the form, with this app and site filled in.
pub(super) fn link(profile: &Profile, app: &AppPath, site: &Host) -> String {
    profile.link(&[("suggest", ""), ("app", app.as_str()), ("to", &site.to_string())]) + "#downloads"
}

/// Leads to the form, with this site filled in.
pub(super) fn link_for_site(profile: &Profile, site: &Host) -> String {
    profile.link(&[("suggest", ""), ("to", &site.to_string())]) + "#downloads"
}

/// Does what someone has filled in.
pub(super) fn command(query: &Query) -> Result<Vec<String>, String> {
    let app: App = query.get("app").ok_or("Choose an app.")?;
    let destination = address_of(query.text("to").unwrap_or_default())?;
    let is_chosen = |(seconds, ..): &&(u64, &str, &str)| query.get("size") == Some(*seconds);
    let (seconds, ..) = SIZES.iter().find(is_chosen).ok_or("Choose a size.")?;
    let time: PauseTime = query.get("time").ok_or("Choose a time.")?;
    let mut words = vec!["pause".to_string(), app.to_string(), destination.to_string()];
    words.extend(format!("above {SPEED} over {seconds} s for {time}").split(' ').map(str::to_string));
    Ok(words)
}

/// The query can suggest what to fill in.
pub(super) fn section(profile: &Profile, rules: &Rules, mut apps: BTreeSet<App>, query: &Query) -> Html {
    let suggested = |key: &str| query.text(key).filter(|text| query.has("suggest") && !text.is_empty());
    let suggested_app = suggested("app").and_then(|app| app.parse::<App>().ok());
    apps.extend(suggested_app.clone());
    let mut apps: Vec<App> = apps.into_iter().filter(|app| matches!(app, App::At(_))).collect();
    apps.sort_by_key(|app| app.name().to_lowercase());
    html! {
        h2.section id="downloads" { "Large downloads" }
        p { "Doorman can stop a download that is larger than you want. It blocks the site for a while, and small files still get through." }
        ul.networks { @for pause in rules.pauses() { (entry(profile, pause)) } }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="pause" value="";
            select name="size" aria-label="Size of a download" {
                @for (seconds, size, example) in SIZES {
                    option value=(seconds) selected[size == "20 MB"] { "over " (size) ", " (example) }
                }
            }
            select name="app" aria-label="App that downloads" {
                option value="*" { "in every app" }
                @for app in &apps { option value=(app) selected[suggested_app.as_ref() == Some(app)] { (app.name()) } }
            }
            input type="text" name="to" placeholder="from any site, or youtube.com" aria-label="Site" value=[suggested("to")];
            select name="time" aria-label="Time without the site" {
                @for time in TIMES { option value=(time) selected[time == "30 min"] { "then blocked for " (time) } }
            }
            button.button { "Save this limit" }
        }
    }
}

fn entry(profile: &Profile, Pause { app, destination, speed, over, time }: &Pause) -> Html {
    let (seconds, bytes) = (over.seconds(), speed.bits_per_second() / 8 * over.seconds());
    let known = SIZES.iter().find(|(other, ..)| *other == seconds && speed.to_string() == SPEED);
    let remove = [("unpause", ""), ("app", &app.to_string()), ("to", &destination.to_string())];
    html! {
        li {
            span.app { strong { (app.name()) } small { (place_name(destination)) } }
            span.amount {
                @if let Some((_, size, _)) = known { "over " (size) } @else { "over " (size(bytes)) " in " (seconds) " s" }
                small { "then blocked for " (time) }
            }
            a.quiet aria-label={ "Remove the pause for " (app.name()) } href=(profile.link(&remove)) { "Remove" }
        }
    }
}
