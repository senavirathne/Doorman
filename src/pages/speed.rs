//! The parts of a profile's page about speeds: the quality of videos, and the speed of any other site.

use maud::{Html, html};

use super::{EVERYTHING, Query, address_of, app_options, place_name};
use crate::{App, Profile, Rules, Speed, SpeedLimit, SpeedUnit, StreamingAddress};

/// What YouTube recommends for each quality, and what an hour uses at most:
/// https://support.google.com/youtube/answer/78358
pub(super) const QUALITIES: [(&str, &str, &str); 4] = [
    ("0.7 Mbit/s", "360p", "0.3 GB"),
    ("1.1 Mbit/s", "480p", "0.5 GB"),
    ("2.5 Mbit/s", "720p", "1.1 GB"),
    ("5 Mbit/s", "1080p", "2.3 GB"),
];
/// Fine on a small screen and in a window.
const GOOD_QUALITY: &str = "1.1 Mbit/s";

/// What someone has filled in: a quality for one streaming site or all of them, or a speed for any other site or an app.
pub(super) fn command(query: &Query, unit: SpeedUnit, streaming: &[StreamingAddress]) -> Result<Vec<String>, String> {
    let speed = || speed_of(query.text("speed").unwrap_or_default(), unit);
    if let Some(to) = query.text("to") {
        let site = address_of(Some(to).filter(|to| !to.trim().is_empty()).ok_or("Say which site.")?)?;
        return Ok(slow(&App::Any, [site.to_string()], Some(speed()?)));
    }
    if query.has("app") {
        let app: App = query.get("app").ok_or("Choose an app.")?;
        return Ok(slow(&app, [EVERYTHING.to_string()], Some(speed()?)));
    }
    let speed = query.get("quality").ok_or("Choose a quality.")?;
    let site = query.text("site").unwrap_or_default();
    if site.is_empty() {
        return Ok(for_streaming(Some(speed)));
    }
    let addresses = streaming.iter().filter(|address| address.is_on && address.site.to_string() == site);
    let hosts: Vec<String> = addresses.map(|address| address.host.to_string()).collect();
    if hosts.is_empty() {
        Err(format!("All addresses of {site} are off."))
    } else {
        Ok(slow(&App::Any, hosts, Some(speed)))
    }
}

/// Sets the speed of these places in an app, or takes it away.
pub(super) fn slow(app: &App, places: impl IntoIterator<Item = String>, speed: Option<Speed>) -> Vec<String> {
    ["slow".to_string(), app.to_string()].into_iter().chain(places).chain(to(speed)).collect()
}

/// Sets the speed for the videos of all streaming sites, or none.
pub(super) fn for_streaming(speed: Option<Speed>) -> Vec<String> {
    ["slow", "streaming"].map(str::to_string).into_iter().chain(to(speed)).collect()
}

fn to(speed: Option<Speed>) -> Vec<String> {
    let words = speed.map_or("never".to_string(), |speed| format!("to {speed}"));
    words.split(' ').map(str::to_string).collect()
}

pub(super) fn speed_of(number: &str, unit: SpeedUnit) -> Result<Speed, String> {
    unit.speed(number).map_err(|_| format!("“{number}” isn’t a speed such as 2.5."))
}

/// A list of qualities, each with the data that it needs. The first one can be to have no limit.
pub(super) fn qualities(none: Option<&str>, present: Option<Speed>, unit: SpeedUnit) -> Html {
    let present = present.or_else(|| GOOD_QUALITY.parse().ok().filter(|_| none.is_none()));
    let is_present = |speed: &str| present.is_some_and(|present| speed.parse() == Ok(present));
    // Someone can have chosen any other speed in Terminal.
    let other = present.filter(|_| !QUALITIES.iter().any(|(speed, ..)| is_present(speed)));
    html! {
        select name="quality" aria-label="Video quality" {
            @if let Some(none) = none { option value="never" selected[present.is_none()] { (none) } }
            @for (speed, quality, an_hour) in QUALITIES {
                option value=(speed) selected[is_present(speed)] { "About " (quality) ", up to " (an_hour) " an hour" }
            }
            @if let Some(speed) = other { option value=(speed) selected { (unit.limit(speed)) } }
        }
    }
}

pub(super) fn quality_section(
    profile: &Profile,
    rules: &Rules,
    streaming: &[StreamingAddress],
    unit: SpeedUnit,
) -> Html {
    let sites: Vec<&[StreamingAddress]> = streaming.chunk_by(|address, next| address.site == next.site).collect();
    let limits_of = |addresses: &[StreamingAddress]| -> Vec<&SpeedLimit> {
        rules.speed_limits().filter(|limit| is_of(limit, addresses)).collect()
    };
    html! {
        h2.section { "Video quality" }
        p {
            "Streaming sites send a video in the quality that the speed allows. A lower one uses less data, and pages stay fast. "
            a.quiet href="?streaming" { "Which sites are these?" }
        }
        ul.networks {
            @if let Some(speed) = rules.streaming_speed() {
                (quality_entry(profile, "All streaming sites", &[("fast", ""), ("to", "streaming")], &[speed], unit))
            }
            @for addresses in &sites {
                @let limits = limits_of(addresses);
                @let hosts: Vec<String> = limits.iter().map(|limit| limit.destination.to_string()).collect();
                @let speeds: Vec<Speed> = limits.iter().map(|limit| limit.speed).collect();
                @if !limits.is_empty() {
                    (quality_entry(profile, &addresses[0].site.to_string(), &[("fast", ""), ("app", "*"), ("to", &hosts.join(" "))], &speeds, unit))
                }
            }
        }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="slow" value="";
            select name="site" aria-label="Streaming site" {
                option value="" { "All streaming sites" }
                @for addresses in &sites { option { (addresses[0].site) } }
            }
            (qualities(None, None, unit))
            button.button { "Save this quality" }
        }
    }
}

/// The speed limits that aren't about videos, and those of single apps.
pub(super) fn section(
    profile: &Profile,
    rules: &Rules,
    streaming: &[StreamingAddress],
    apps: &[&App],
    unit: SpeedUnit,
) -> Html {
    let number = |label: &str| {
        html! {
            label {
                input.quantity type="number" name="speed" required min="0.01" max="100000" step="any" placeholder="3" aria-label=(label);
                " " (unit)
            }
        }
    };
    html! {
        h2.section { "Speed of a site or an app" }
        p { "All its connections together get no more than this speed. The rest stays free for everything else." }
        ul.networks {
            @for limit in rules.speed_limits().filter(|limit| !is_of(limit, streaming)) { (entry(profile, limit, unit)) }
        }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="slow" value="";
            input type="text" name="to" required placeholder="example.com, or https://…" aria-label="Another site";
            (number("Its speed"))
            button.button { "Slow this site down" }
        }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="slow" value="";
            select name="app" required aria-label="App to slow down" {
                option value="" { "Choose an app" }
                (app_options(apps, None))
            }
            (number("Speed of the app"))
            button.button { "Slow this app down" }
        }
    }
}

/// Whether it slows down one of these addresses in every app.
fn is_of(limit: &SpeedLimit, addresses: &[StreamingAddress]) -> bool {
    limit.app == App::Any && addresses.iter().any(|address| address.host == limit.destination.host)
}

fn quality_entry(profile: &Profile, name: &str, remove: &[(&str, &str)], speeds: &[Speed], unit: SpeedUnit) -> Html {
    let highest = speeds.iter().max_by_key(|speed| speed.bits_per_second()).copied();
    let known = QUALITIES.iter().find(|(speed, ..)| speed.parse().ok() == highest);
    html! {
        li {
            span.app { strong { (name) } }
            span.amount {
                @match (known, highest) {
                    (Some((_, quality, an_hour)), _) => { "About " (quality) small { "up to " (an_hour) " an hour" } }
                    (None, Some(speed)) => { (unit.limit(speed)) }
                    (None, None) => {}
                }
            }
            a.quiet aria-label={ "Remove the quality of " (name) } href=(profile.link(remove)) { "Remove" }
        }
    }
}

fn entry(profile: &Profile, SpeedLimit { app, destination, speed }: &SpeedLimit, unit: SpeedUnit) -> Html {
    let is_everything = *destination == EVERYTHING;
    let place = if is_everything { "all connections".to_string() } else { place_name(destination) };
    let (name, place) = match app {
        App::Any if is_everything => ("Every app together", None),
        App::Any => (place.as_str(), None),
        App::At(_) | App::Pattern(_) => (app.name(), Some(&place)),
    };
    let remove = [("fast", ""), ("app", &app.to_string()), ("to", &destination.to_string())];
    html! {
        li {
            span.app { strong { (name) } @if let Some(place) = place { small { (place) } } }
            span.amount { (unit.limit(*speed)) }
            a.quiet aria-label={ "Remove the limit for " (name) } href=(profile.link(&remove)) { "Remove" }
        }
    }
}
