//! What someone wants to change, while macOS asks them, and what has become of it. In the menu and in the simple window, that
//! stands next to what they have clicked, for as long as it takes to read it.

use std::time::{Duration, Instant};

use maud::{Html, html};

use super::Query;
use crate::{Action, App, Destination, Host, Rule, Site, command_line};

const READING_TIME: Duration = Duration::from_secs(8);

/// What a click is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Control {
    /// An app, a site or a single address.
    Place(App, Destination),
    Profile,
    Limit,
    Quality,
    Ads,
    Other,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Answer {
    /// macOS still asks.
    Waiting,
    Cancelled(Instant),
    Approved(Instant),
}

/// The last change that someone wanted.
#[derive(Clone)]
pub(super) struct Asked {
    pub(super) about: Control,
    pub(super) answer: Answer,
}

impl Control {
    pub(super) fn of(query: &Query) -> Self {
        let app = query.get::<App>("app");
        let site = query.text("site").and_then(|host| host.parse().ok()).map(|host| Host::Site(Site::of(&host)));
        let to = site.map(|host| Destination { host, port: None }).or_else(|| query.get("to"));
        let rule = query.get::<Rule>("rule").map(|rule| (rule.app, rule.destination));
        // Such as `slow /Applications/Mail.app example.com to 2.5 Mbit/s`
        let slow = query.text("slow").and_then(|words| command_line::split(words).ok());
        let slow = slow.and_then(|words| Some((words.get(1)?.parse().ok()?, words.get(2)?.parse().ok()?)));
        match () {
            () if query.has("use") => Self::Profile,
            () if query.has("amount") => Self::Limit,
            () if query.has("quality") => Self::Quality,
            () if query.has("ads") => Self::Ads,
            () => match rule.or(slow).or_else(|| Some((app?, to.unwrap_or(Destination::EVERYTHING)))) {
                Some((app, to)) => Self::Place(app, to),
                None => Self::Other,
            },
        }
    }

    /// Whether a click on it is about this too. A rule can be for every app.
    fn covers(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Place(App::Any, to), Self::Place(_, other)) => to == other,
            _ => self == other,
        }
    }
}

/// What applies to something now, such as `Mail` `is` `allowed`.
pub(super) struct Fact<'a> {
    pub(super) who: &'a str,
    pub(super) verb: &'a str,
    pub(super) state: &'a str,
}

impl Asked {
    /// None once everybody has read it.
    pub(super) fn is_new(&self) -> bool {
        match self.answer {
            Answer::Waiting => true,
            Answer::Cancelled(when) | Answer::Approved(when) => when.elapsed() < READING_TIME,
        }
    }

    /// For the row of this subject. None if someone has clicked something else. VoiceOver says it with the name.
    pub(super) fn note(&self, about: &Control, fact: Fact) -> Option<Html> {
        let Fact { who, verb, state } = fact;
        let (shown, said) = match self.answer {
            Answer::Waiting => (WAITING.to_string(), WAITING.to_string()),
            Answer::Cancelled(_) => {
                (format!("Cancelled · still {state}"), format!("Cancelled. {who} {verb} still {state}."))
            }
            Answer::Approved(_) => (format!("{} now", capitalized(state)), format!("{who} {verb} {state} now.")),
        };
        self.about.covers(about).then(|| html! { small class="answer" data-said=(said) { (shown) } })
    }
}

pub(super) const WAITING: &str =
    if cfg!(windows) { "Waiting for Windows approval…" } else { "Waiting for macOS approval…" };

/// For a page without a row for it.
pub(super) fn said(is_approved: Option<bool>) -> Html {
    let text = is_approved.map(|is_approved| if is_approved { "Done." } else { "Cancelled. Nothing has changed." });
    html! { p.said.shown[is_approved == Some(false)] role="status" { @if let Some(text) = text { (text) } } }
}

pub(super) fn decided(state: Option<Action>) -> &'static str {
    match state {
        Some(Action::Allow) => "allowed",
        Some(Action::Block) => "blocked",
        None => "undecided",
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}
