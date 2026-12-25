//! The page with all times at which Doorman uses a profile by itself, in both modes.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{DAYS, Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, words};
use crate::{Mode, Moment, Profile, ProfileName, Schedule, Timetable};

impl<D: Desktop> Pages<D> {
    /// Adds a time or removes one, if someone has asked for that.
    pub(super) fn change_schedule(&self, query: &Query) -> Result<(), String> {
        let Some(profile) = query.get::<ProfileName>("profile") else { return Ok(()) };
        let command = |command: &str, times: String| {
            let times = times.split(' ').map(str::to_string);
            self.request_all(&[words(&[&command, &profile]).into_iter().chain(times).collect()])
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
        command("schedule", format!("{} {from}-{to}", days.join(" ")))
    }

    pub(super) fn schedule_page(&self, query: &Query, mode: Mode, problem: Option<String>) -> io::Result<Html> {
        let (profiles, now, is_simple) = (self.profiles.list()?, self.desktop.now(), mode == Mode::Simple);
        let timetable = Timetable::new(&profiles);
        Ok(html! {
            @if !is_simple { (navigation(&profiles, &Page::Schedule)) }
            main.simple[is_simple] {
                h1 { "Schedule" }
                p { "Doorman can use a profile by itself, at the times that you choose here. When a time is over, it goes back to the profile from before." }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if profiles.len() < 2 {
                    p.note { "You have only one profile, so there is nothing to switch to yet. Add another one first, such as one for work or for a journey." }
                    div.buttons { a.button href={ "?" @if is_simple { "mode=advanced&" } "new" } { "New profile" } }
                } @else {
                    @if let Some(state) = state(&profiles, &timetable, now) { p.note { (state) } }
                    (times(&profiles, &timetable, now))
                    h2.section { "Add a time" }
                    (form(&profiles, query.has("once"), now))
                }
                @if is_simple { div.buttons { a.button href="?" { "Done" } } }
                (mode_switch(mode, false))
            }
        })
    }
}

/// What the schedule does right now, or next.
fn state(profiles: &[Profile], timetable: &Timetable, now: Moment) -> Option<String> {
    let in_use = profiles.iter().find(|profile| profile.is_in_use).map(|profile| &profile.name);
    let (planned, change) = (timetable.profile_at(now), timetable.next_change(now));
    let until = change.map(|change| format!(" until {}", change.brief(now))).unwrap_or_default();
    match (in_use, planned) {
        (None, _) if planned.is_some() || change.is_some() => {
            Some("Doorman is off, so it doesn’t follow the schedule.".to_string())
        }
        (Some(in_use), Some(planned)) if in_use == planned => Some(format!("{planned} is in use{until}.")),
        (Some(in_use), Some(planned)) => {
            Some(format!("It is time for {planned}, but someone has chosen {in_use}. That stays{until}."))
        }
        (_, None) => {
            let change = change?;
            Some(format!("Next: {}, {}.", timetable.profile_at(change)?, change.with_date(now)))
        }
        _ => None,
    }
}

fn times(profiles: &[Profile], timetable: &Timetable, now: Moment) -> Html {
    let all =
        || profiles.iter().flat_map(|profile| profile.schedules.iter().map(move |schedule| (&profile.name, schedule)));
    let is_now =
        |name: &ProfileName, schedule: &Schedule| timetable.profile_at(now) == Some(name) && schedule.includes(now);
    let remove = |name: &ProfileName, schedule: &Schedule| {
        let pairs = [("schedule", String::new()), ("profile", name.to_string()), ("remove", schedule.to_string())];
        format!("?{}", Serializer::new(String::new()).extend_pairs(pairs).finish())
    };
    html! {
        @if all().next().is_none() {
            p.empty { "There are no times yet." }
        } @else {
            ul data-list {
                @for (name, schedule) in all() {
                    @let label = schedule.label(now);
                    li data-key={ (name) " " (schedule) } {
                        span.app { strong { (name) } small { (label) } }
                        @if is_now(name, schedule) { span.in-use { "Now" } }
                        a.quiet aria-label={ "Remove " (name) ", " (label) } href=(remove(name, schedule)) { "Remove" }
                    }
                }
            }
        }
        @if all().count() > 1 {
            p { "If two times overlap, a date comes before the days of the week. Otherwise, the one that began later counts." }
        }
    }
}

fn form(profiles: &[Profile], is_once: bool, now: Moment) -> Html {
    let field = |moment: Moment| format!("{}T{:02}:{:02}", moment.day, moment.hour, moment.minute);
    let next_hour = Moment { minute: 0, second: 0, ..now.in_an_hour() };
    let is_other = |profile: &&Profile| !profile.is_in_use;
    let suggested = profiles.iter().find(is_other).map(|profile| &profile.name);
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
                    @for profile in profiles { option value=(profile.name) selected[suggested == Some(&profile.name)] { (profile.name) } }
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
    }
}
