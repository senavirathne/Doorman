//! The part of a profile's page about its speed limits.

use maud::{Html, html};

use super::EVERYTHING;
use crate::speed::{SITES, hosts_of};
use crate::{App, Destination, Profile, Rules, Speed, SpeedLimit, SpeedUnit, size};

/// What YouTube recommends for each quality: https://support.google.com/youtube/answer/78358
pub(super) const QUALITIES: [(&str, &str); 4] =
    [("0.7 Mbit/s", "360p"), ("1.1 Mbit/s", "480p"), ("2.5 Mbit/s", "720p"), ("5 Mbit/s", "1080p")];

/// The destinations that someone chose in the form. A domain comes before a site.
pub(super) fn chosen(site: Option<&str>, domain: &str) -> Result<Vec<Destination>, String> {
    let mistake = |_| format!("“{domain}” isn’t a domain such as example.com or *.example.com.");
    if !domain.is_empty() {
        return Ok(vec![domain.parse().map_err(mistake)?]);
    }
    let hosts = site.and_then(hosts_of).ok_or("Choose a site.")?;
    hosts.iter().map(|host| host.parse().map_err(mistake)).collect()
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

/// Lets every app reach these destinations at this speed.
pub(super) fn command(destinations: &[Destination], speed: Speed) -> Vec<String> {
    let mut words = vec!["slow".to_string(), App::Any.to_string()];
    words.extend(destinations.iter().map(ToString::to_string));
    words.extend(format!("to {speed}").split(' ').map(str::to_string));
    words
}

pub(super) fn section(profile: &Profile, rules: &Rules, unit: SpeedUnit) -> Html {
    html! {
        h2.section { "Speed limits" }
        p { "Streaming sites choose the video quality by the speed they get. Slow their videos down, and they use less data. The rest of a site stays fast, except for the pictures on Instagram." }
        p { "For other sites, play a video and look under Connections for the host with the most data." }
        ul.networks { @for limit in rules.speed_limits() { (entry(profile, limit, unit)) } }
        form.settings {
            input type="hidden" name="profile" value=(profile.name);
            input type="hidden" name="slow" value="";
            select name="site" aria-label="Site" { @for (name, _) in SITES { option { (name) } } }
            input type="text" name="domain" placeholder="or *.example.com" aria-label="Another domain";
            select name="speed" aria-label="Speed" {
                @for (speed, quality) in QUALITIES { option value=(speed) { (speed.parse().map(|speed| unit.limit(speed)).unwrap_or_default()) ", for about " (quality) } }
            }
            label {
                input.quantity type="number" name="custom" min="0.01" max="100000" step="any" placeholder="or 3" aria-label="Another speed";
                " " (unit)
            }
            button.button { "Save this speed" }
        }
    }
}

fn entry(profile: &Profile, SpeedLimit { app, destination, speed }: &SpeedLimit, unit: SpeedUnit) -> Html {
    let host = destination.to_string();
    let site = SITES.iter().find(|(_, hosts)| hosts.contains(&host.as_str())).map(|(name, _)| *name);
    let place = if *destination == EVERYTHING { "every address" } else { &host };
    let (name, place) = match app {
        App::Any => (site.unwrap_or(place), site.map(|_| place)),
        App::At(_) | App::Pattern(_) => (app.name(), Some(place)),
    };
    let remove = [("fast", ""), ("app", &app.to_string()), ("to", &host)];
    html! {
        li {
            span.app { strong { (name) } @if let Some(place) = place { small { (place) } } }
            span.amount { (unit.limit(*speed)) small { "at most " (an_hour(*speed)) } }
            a.quiet aria-label={ "Remove the limit for " (name) } href=(profile.link(&remove)) { "Remove" }
        }
    }
}

fn an_hour(speed: Speed) -> String {
    format!("{} an hour", size(speed.bits_per_second() / 8 * 3600))
}
