//! The page with all times at which Doorman uses a profile by itself or is off, in both modes.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{DAYS, Desktop, Page, Pages, Query, in_use, mode_switch, navigation, problem_note, words};
use crate::automatic::are_ambiguous;
use crate::{Choice, Mode, Moment, Profile, Schedule, Timetable};

impl<D: Desktop> Pages<D> {
    /// Adds a time or removes one, if someone has asked for that and not only for a preview.
    pub(super) fn change_schedule(&self, query: &Query) -> Result<(), String> {
        let Some(choice) = query.get::<Choice>("profile").filter(|_| !query.has("preview")) else { return Ok(()) };
        let command = |command: &str, times: &str| {
            let times = times.split(' ').map(str::to_string);
            self.request_all(&[words(&[&command, &choice]).into_iter().chain(times).collect()])
        };
        match query.text("remove") {
            Some(times) => command("unschedule", times),
            None => command("schedule", &times_of(query)?),
        }
    }

    pub(super) fn schedule_page(&self, query: &Query, mode: Mode, problem: Option<String>) -> io::Result<Html> {
        let (profiles, now, is_simple) = (self.profiles.list()?, self.desktop.now(), mode == Mode::Simple);
        let (timetable, in_use) = (self.timetable(&profiles)?, in_use(&profiles));
        Ok(html! {
            @if !is_simple { (navigation(&profiles, &Page::Schedule)) }
            main.simple[is_simple] {
                h1 { "Schedule" }
                p { "At the times that you choose here, Doorman uses a profile by itself, or turns itself off. When a time is over, it goes back to what was in use before." }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(state) = state(&in_use, &timetable, now) { p.note { (state) } }
                (times(&timetable, now))
                h2.section { "Add a time" }
                (form(&profiles, query, now))
                @if is_simple { div.buttons { a.button href="?" { "Done" } } }
                (mode_switch(mode, false))
            }
        })
    }
}

/// What someone has filled in, as the command reads it.
fn times_of(query: &Query) -> Result<String, String> {
    let time = |key| query.text(key).filter(|time| !time.is_empty()).ok_or("Choose when it begins and when it ends.");
    let (from, to) = (time("from")?, time("to")?);
    if query.has("once") {
        let [from, to] = [from, to].map(|moment| moment.replace('T', " ")); // as in a field for a date and a time
        let is_in_order = from.parse::<Moment>().ok().zip(to.parse().ok()).is_some_and(|(from, to)| from < to);
        return if is_in_order { Ok(format!("{from} to {to}")) } else { Err("It has to end after it begins.".into()) };
    }
    let days: Vec<&str> = DAYS.iter().map(|(day, _)| *day).filter(|day| query.has(day)).collect();
    if days.is_empty() {
        return Err("Choose at least one day.".to_string());
    }
    if are_ambiguous(&format!("{from}-{to}")) {
        return Err("It begins and ends at the same time. For a whole day, choose 00:00 for both.".to_string());
    }
    Ok(format!("{} {from}-{to}", days.join(" ")))
}

/// What the schedule does right now, or next.
pub(super) fn state(in_use: &Choice, timetable: &Timetable, now: Moment) -> Option<String> {
    let change = timetable.next_change(now);
    let Some(planned) = timetable.at(now) else {
        let change = change?;
        return Some(format!("Next: {}, {}.", timetable.at(change)?, change.with_date(now)));
    };
    let until = change.map(|change| format!(" until {}", change.brief_end(now))).unwrap_or_default();
    Some(match in_use {
        in_use if in_use != planned => {
            format!("It is time for {planned}, but someone has chosen {in_use}. That stays{until}.")
        }
        Choice::Profile(name) => format!("{name} is in use{until}."),
        Choice::Off => format!("Doorman is off{until}."),
    })
}

fn times(timetable: &Timetable, now: Moment) -> Html {
    let is_now = |choice: &Choice, schedule: &Schedule| timetable.at(now) == Some(choice) && schedule.includes(now);
    let remove = |choice: &Choice, schedule: &Schedule| {
        let pairs = [("schedule", String::new()), ("profile", choice.to_string()), ("remove", schedule.to_string())];
        format!("?{}", Serializer::new(String::new()).extend_pairs(pairs).finish())
    };
    html! {
        @if timetable.times().next().is_none() {
            p.empty { "There are no times yet." }
        } @else {
            ul data-list {
                @for (choice, schedule) in timetable.times() {
                    @let label = schedule.label(now);
                    li data-key={ (choice) " " (schedule) } {
                        span.app { strong { (choice) } small { (label) } }
                        @if is_now(choice, schedule) { span.in-use { "Now" } }
                        a.quiet aria-label={ "Remove " (choice) ", " (label) } href=(remove(choice, schedule)) { "Remove" }
                    }
                }
            }
        }
        @if timetable.times().count() > 1 {
            p { "If two times overlap, a date comes before the days of the week. Otherwise, the one that began later counts." }
        }
    }
}

/// Someone has to choose what happens then, because every app can connect while Doorman is off. Below it stands what the time
/// means, before anybody approves it.
fn form(profiles: &[Profile], query: &Query, now: Moment) -> Html {
    let (is_once, is_preview) = (query.has("once"), query.has("preview"));
    let field = |moment: Moment| format!("{}T{:02}:{:02}", moment.day, moment.hour, moment.minute);
    let next_hour = Moment { minute: 0, second: 0, ..now.in_an_hour() };
    let value = |key: &str, usual: String| query.text(key).filter(|_| is_preview).map_or(usual, str::to_string);
    let chosen: Option<Choice> = query.get("profile").filter(|_| is_preview);
    let is_chosen = |choice: &Choice| chosen.as_ref() == Some(choice);
    let start = if is_once { "?schedule&once" } else { "?schedule" };
    html! {
        div.kinds role="radiogroup" aria-label="How often" {
            a role="radio" aria-checked=(!is_once) href="?schedule" { "Every week" }
            a role="radio" aria-checked=(is_once) href="?schedule&once" { "On a date" }
        }
        form.settings.times.previewed {
            input type="hidden" name="schedule" value="";
            label {
                "Profile "
                select name="profile" required aria-label="Profile" {
                    option value="" selected[chosen.is_none()] { "Choose a profile…" }
                    @for profile in profiles {
                        @let choice = Choice::Profile(profile.name.clone());
                        option value=(choice) selected[is_chosen(&choice)] { (choice) }
                    }
                    option value=(Choice::Off) selected[is_chosen(&Choice::Off)] { "Turn Doorman off" }
                }
            }
            @if is_once {
                input type="hidden" name="once" value="";
                span {
                    input type="datetime-local" name="from" required aria-label="From" value=(value("from", field(next_hour)));
                    " to "
                    input type="datetime-local" name="to" required aria-label="To" value=(value("to", field(next_hour.in_an_hour())));
                }
            } @else {
                span.days {
                    @for (index, (day, name)) in DAYS.iter().enumerate() {
                        @let is_on = if is_preview { query.has(day) } else { index < 5 };
                        label { input type="checkbox" name=(day) value="on" checked[is_on]; (name) }
                    }
                }
                span {
                    input type="time" name="from" required aria-label="From" value=(value("from", "09:00".to_string()));
                    " to "
                    input type="time" name="to" required aria-label="To" value=(value("to", "17:00".to_string()));
                }
            }
            div.preview aria-live="polite" { @if is_preview { strong { (meaning(chosen.as_ref(), query, now)) } } }
            div.buttons {
                @if is_preview { a.button.cancel href=(start) { "Cancel" } }
                button.button.main[chosen.is_some()] {
                    @match &chosen {
                        None => { "Add…" }
                        Some(Choice::Off) => { "Schedule time off…" }
                        Some(Choice::Profile(name)) => { "Schedule " (name) "…" }
                    }
                }
            }
        }
    }
}

/// What someone would approve, or what is still missing.
fn meaning(chosen: Option<&Choice>, query: &Query, now: Moment) -> String {
    let Some(choice) = chosen else { return "Choose a profile, or turn Doorman off at that time.".to_string() };
    let schedule = times_of(query)
        .and_then(|times| times.parse::<Schedule>().map_err(|_| "Choose when it begins and when it ends.".to_string()));
    match (schedule, choice) {
        (Err(missing), _) => missing,
        (Ok(schedule), Choice::Off) => format!("Every app can connect {}.", schedule.when(now)),
        (Ok(schedule), Choice::Profile(name)) => format!("Doorman uses {name} {}.", schedule.when(now)),
    }
}
