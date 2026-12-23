//! The part of a profile's page about its speed limits.

use maud::{Html, html};

use super::{EVERYTHING, Query};
use crate::{App, Destination, Profile, Rules, Speed, SpeedLimit, SpeedUnit, StreamingAddress, size};

/// What YouTube recommends for each quality: https://support.google.com/youtube/answer/78358
pub(super) const QUALITIES: [(&str, &str); 4] =
    [("0.7 Mbit/s", "360p"), ("1.1 Mbit/s", "480p"), ("2.5 Mbit/s", "720p"), ("5 Mbit/s", "1080p")];

/// What someone has chosen in the form. A domain comes before a site, and without a site it is for all of them.
pub(super) fn command(query: &Query, unit: SpeedUnit, streaming: &[StreamingAddress]) -> Result<Vec<String>, String> {
    let speed = chosen_speed(query.text("custom"), query.get("speed"), unit)?;
    let [domain, site] = ["domain", "site"].map(|key| query.text(key).unwrap_or_default().trim());
    let places: Vec<String> = match (domain, site) {
        ("", "") => return Ok(for_streaming(Some(speed))),
        ("", site) => {
            let addresses = streaming.iter().filter(|address| address.is_on && address.site.to_string() == site);
            addresses.map(|address| address.host.to_string()).collect()
        }
        (domain, _) => {
            let mistake = |_| format!("“{domain}” isn’t a domain such as example.com or *.example.com.");
            vec![domain.parse::<Destination>().map_err(mistake)?.to_string()]
        }
    };
    if places.is_empty() {
        return Err(format!("All addresses of {site} are off."));
    }
    let speed = format!("to {speed}");
    let words = ["slow", "*"].into_iter().chain(places.iter().map(String::as_str)).chain(speed.split(' '));
    Ok(words.map(str::to_string).collect())
}

/// Sets the speed for the videos of all streaming sites, or none.
pub(super) fn for_streaming(speed: Option<Speed>) -> Vec<String> {
    let speed = speed.map_or("never".to_string(), |speed| format!("to {speed}"));
    ["slow", "streaming"].into_iter().chain(speed.split(' ')).map(str::to_string).collect()
}

/// Any number that someone has typed comes before the choice.
pub(super) fn chosen_speed(typed: Option<&str>, choice: Option<Speed>, unit: SpeedUnit) -> Result<Speed, String> {
    match typed.filter(|number| !number.trim().is_empty()) {
        Some(number) => speed_of(number, unit),
        None => choice.ok_or("Choose a speed.".to_string()),
    }
}

pub(super) fn speed_of(number: &str, unit: SpeedUnit) -> Result<Speed, String> {
    unit.speed(number).map_err(|_| format!("“{number}” isn’t a speed such as 2.5."))
}

/// A list of speeds, and a field for any other. Shows the present speed. The first choice can be to have none.
pub(super) fn choices(none: Option<&str>, present: Option<Speed>, unit: SpeedUnit) -> Html {
    let speeds: Vec<(Speed, &str)> =
        QUALITIES.iter().filter_map(|(speed, quality)| Some((speed.parse().ok()?, *quality))).collect();
    let other = present.filter(|present| !speeds.iter().any(|(speed, _)| speed == present));
    html! {
        select name="speed" aria-label="Speed" {
            @if let Some(none) = none { option value="never" selected[present.is_none()] { (none) } }
            @for (speed, quality) in &speeds {
                option value=(speed) selected[present == Some(*speed)] { (unit.limit(*speed)) ", for about " (quality) }
            }
            @if let Some(speed) = other { option value=(speed) selected { (unit.limit(speed)) } }
        }
        label {
            input.quantity type="number" name="custom" min="0.01" max="100000" step="any" placeholder="or 3" aria-label="Another speed";
            " " (unit)
        }
    }
}

pub(super) fn section(profile: &Profile, rules: &Rules, streaming: &[StreamingAddress], unit: SpeedUnit) -> Html {
    let sites = streaming.chunk_by(|address, next| address.site == next.site).map(|addresses| &addresses[0].site);
    html! {
        h2.section { "Speed limits" }
        p {
            "Streaming sites choose the video quality by the speed they get. Slow their videos down, and they use less data. "
            a.quiet href="?streaming" { "Streaming sites" } " has the addresses that their videos come from."
        }
        ul.networks {
            @if let Some(speed) = rules.streaming_speed() {
                (line("All streaming sites", None, speed, "for each address", unit, &profile.link(&[("fast", ""), ("to", "streaming")])))
            }
            @for limit in rules.speed_limits() { (entry(profile, limit, streaming, unit)) }
        }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="slow" value="";
            select name="site" aria-label="Site" { option value="" { "All streaming sites" } @for site in sites { option { (site) } } }
            input type="text" name="domain" placeholder="or *.example.com" aria-label="Another domain";
            (choices(None, None, unit))
            button.button { "Save this speed" }
        }
    }
}

fn entry(
    profile: &Profile,
    SpeedLimit { app, destination, speed }: &SpeedLimit,
    streaming: &[StreamingAddress],
    unit: SpeedUnit,
) -> Html {
    let host = destination.to_string();
    let site =
        streaming.iter().find(|address| address.host == destination.host).map(|address| address.site.to_string());
    let place = if *destination == EVERYTHING { "every address" } else { &host };
    let (name, place) = match (app, &site) {
        (App::Any, Some(site)) => (site.as_str(), Some(place)),
        (App::Any, None) => (place, None),
        (App::At(_) | App::Pattern(_), _) => (app.name(), Some(place)),
    };
    let remove = profile.link(&[("fast", ""), ("app", &app.to_string()), ("to", &host)]);
    line(name, place, *speed, "", unit, &remove)
}

fn line(name: &str, place: Option<&str>, speed: Speed, share: &str, unit: SpeedUnit, remove: &str) -> Html {
    html! {
        li {
            span.app { strong { (name) } @if let Some(place) = place { small { (place) } } }
            span.amount { (unit.limit(speed)) small { "at most " (an_hour(speed)) " " (share) } }
            a.quiet aria-label={ "Remove the limit for " (name) } href=(remove) { "Remove" }
        }
    }
}

fn an_hour(speed: Speed) -> String {
    format!("{} an hour", size(speed.bits_per_second() / 8 * 3600))
}
