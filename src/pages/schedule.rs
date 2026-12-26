//! The page with all times at which Doorman uses a profile by itself or is off, in both modes.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{DAYS, Desktop, Page, Pages, Query, in_use, mode_switch, navigation, problem_note, words};
use crate::automatic::are_ambiguous;
use crate::{Choice, Mode, Moment, Profile, Schedule, Timetable};

impl<D: Desktop> Pages<D> {
    /// Adds a time or removes one, if someone has asked for that.
    pub(super) fn change_schedule(&self, query: &Query) -> Result<(), String> {
        let Some(choice) = query.get::<Choice>("profile") else { return Ok(()) };
        let command = |command: &str, times: String| {
            let times = times.split(' ').map(str::to_string);
            self.request_all(&[words(&[&command, &choice]).into_iter().chain(times).collect()])
        };
        if let Some(times) = query.text("remove") {
            return command("unschedule", times.to_string());
        }
        let time =
            |key| query.text(key).filter(|time| !time.is_empty()).ok_or("Choose when it begins and when it ends.");
        let (from, to) = (time("from")?, time("to")?);
        if query.has("once") {
            let [from, to] = [from, to].map(|moment| moment.replace('T', " ")); // as in a field for a date and a time
            let is_in_order = from.parse::<Moment>().ok().zip(to.parse().ok()).is_some_and(|(from, to)| from < to);
            return if is_in_order {
                command("schedule", format!("{from} to {to}"))
            } else {
                Err("It has to end after it begins.".into())
            };
        }
        let days: Vec<&str> = DAYS.iter().map(|(day, _)| *day).filter(|day| query.has(day)).collect();
        if days.is_empty() {
            return Err("Choose at least one day.".to_string());
        }
        if are_ambiguous(&format!("{from}-{to}")) {
            return Err("It begins and ends at the same time. For a whole day, choose 00:00 for both.".to_string());
        }
        command("schedule", format!("{} {from}-{to}", days.join(" ")))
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
                (form(&profiles, &in_use, query.has("once"), now))
                @if is_simple { div.buttons { a.button href="?" { "Done" } } }
                (mode_switch(mode, false))
            }
        })
    }
}

/// What the schedule does right now, or next.
fn state(in_use: &Choice, timetable: &Timetable, now: Moment) -> Option<String> {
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

fn form(profiles: &[Profile], in_use: &Choice, is_once: bool, now: Moment) -> Html {
    let field = |moment: Moment| format!("{}T{:02}:{:02}", moment.day, moment.hour, moment.minute);
    let next_hour = Moment { minute: 0, second: 0, ..now.in_an_hour() };
    let choices = profiles.iter().map(|profile| Choice::Profile(profile.name.clone())).chain([Choice::Off]);
    let choices: Vec<Choice> = choices.collect();
    let suggested = choices.iter().find(|choice| *choice != in_use);
    html! {
        div.kinds role="radiogroup" aria-label="How often" {
            a role="radio" aria-checked=(!is_once) href="?schedule" { "Every week" }
            a role="radio" aria-checked=(is_once) href="?schedule&once" { "On a date" }
        }
        form.settings.times {
            input type="hidden" name="schedule" value="";
            label {
                "Profile "
                select name="profile" aria-label="Profile" {
                    @for choice in &choices { option value=(choice) selected[suggested == Some(choice)] { (choice) } }
                }
            }
            @if is_once {
                input type="hidden" name="once" value="";
                span {
                    input type="datetime-local" name="from" required aria-label="From" value=(field(next_hour));
                    " to "
                    input type="datetime-local" name="to" required aria-label="To" value=(field(next_hour.in_an_hour()));
                }
            } @else {
                span.days {
                    @for (index, (day, name)) in DAYS.iter().enumerate() {
                        label { input type="checkbox" name=(day) value="on" checked[index < 5]; (name) }
                    }
                }
                span {
                    input type="time" name="from" required aria-label="From" value="09:00";
                    " to "
                    input type="time" name="to" required aria-label="To" value="17:00";
                }
            }
            button.button { "Add…" }
        }
        p { "While Doorman is off, every app can connect." }
    }
}
