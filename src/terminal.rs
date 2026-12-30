//! What the `doorman` command shows, for people and for AIs.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::fmt;

use crate::data_use::CALLS;
use crate::report::cell;
use crate::{
    Action, Activity, AiChange, BlocklistStatus, Choice, CountrySummary, Coverage, DataUse, DayUse, Destination,
    Difference, End, Host, LimitUse, LineCoverage, ListName, ListSource, Moment, OwnList, PlaceUse, Profile,
    Protection, Proxy, ProxyName, Purpose, RecentConnection, Router, Rule, Schedule, SpeedUnit, StreamingAddress,
    Timetable, command_line, short_names, size,
};

/// What is in use, and what has just happened.
#[derive(Clone, Copy)]
pub struct Status<'a> {
    /// The one in use, or the one to go back to.
    pub profile: &'a Profile,
    /// None if the firewall is off.
    pub activity: Option<&'a Activity>,
    pub blocklists: &'a [ListSource],
    /// Those that connect this Mac to the internet.
    pub routers: &'a [Router],
    pub speed_unit: SpeedUnit,
}

impl fmt::Display for Status<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let profile = self.profile.to_string();
        let profile = profile.trim_start_matches(['*', ' ']);
        let Some(Activity { questions, recent, data, limits, problems, protection, .. }) = self.activity else {
            return writeln!(
                formatter,
                "Doorman isn't running, so every app can connect. “doorman start” starts it with the profile {profile}."
            );
        };
        if !self.profile.is_in_use {
            return writeln!(
                formatter,
                "Doorman is off, because no profile is in use. Every app can connect. “doorman on” uses the profile {profile} again."
            );
        }
        writeln!(formatter, "Doorman is on, with the profile {profile}.")?;
        if *protection != Protection::Everything {
            writeln!(formatter, "{}. {}", protection.title(), protection.text())?;
        }
        let (today, speed) = (data.iter().map(|data| data.today).sum(), data.iter().map(|data| data.speed).sum());
        writeln!(formatter, "Data: {} today, {} now", size(today), self.speed_unit.text_or_zero(speed))?;
        for LimitUse { part, used, limit } in limits {
            let now = Moment::now();
            let part = if part.is_everything() { String::new() } else { format!(" for {}", part.label()) };
            writeln!(formatter, "Limit{part}: {} of {} used {}", size(*used), size(limit.bytes), limit.span(now))?;
            limit.until.map_or(Ok(()), |end| writeln!(formatter, "It ends at {}", end.brief(now)))?;
        }
        writeln!(formatter, "Blocklists: {}", list_or(self.blocklists, "none"))?;
        writeln!(formatter, "Network: {}", list_or(self.routers, "none"))?;
        problems.iter().try_for_each(|problem| writeln!(formatter, "Problem with {problem}"))?;
        if !questions.is_empty() {
            writeln!(
                formatter,
                "\nDoorman waits for an answer. Allow or block it in the alert on the screen, or with a command such as:"
            )?;
            questions
                .iter()
                .try_for_each(|rule| writeln!(formatter, "  doorman {}", command_line::join(rule.words())))?;
        }
        let trying = recent.iter().filter(|recent| recent.is_trying());
        let allowed = trying.map(|RecentConnection { rule, .. }| Rule {
            action: Action::Allow,
            destination: Destination { port: None, ..rule.destination.clone() },
            ..rule.clone()
        });
        let allowed: BTreeSet<Vec<String>> = allowed.map(|rule| rule.words()).collect();
        if !allowed.is_empty() {
            writeln!(formatter, "\nThese keep trying, although Doorman blocks them. This would allow them:")?;
            allowed.iter().try_for_each(|words| writeln!(formatter, "  doorman {}", command_line::join(words)))?;
        }
        writeln!(formatter, "\nThe latest connections, the newest first:")?;
        recent.iter().take(30).try_for_each(|connection| {
            write!(formatter, "  {}", connection.rule)?;
            let started_by = short_names(&connection.started_by);
            if started_by.is_empty() { writeln!(formatter) } else { writeln!(formatter, " (started by {started_by})") }
        })
    }
}

fn list_or(items: &[impl ToString], nothing: &str) -> String {
    let items: Vec<String> = items.iter().map(ToString::to_string).collect();
    if items.is_empty() { nothing.to_string() } else { items.join(", ") }
}

/// All times, with a star at those that count now.
pub fn schedule_text(timetable: &Timetable, now: Moment) -> String {
    let planned = timetable.at(now);
    let line = |(choice, schedule): &(Choice, Schedule)| {
        let star = if planned == Some(choice) && schedule.includes(now) { '*' } else { ' ' };
        format!("{star} {choice}: {schedule}\n")
    };
    let lines: String = timetable.times().map(line).collect();
    if lines.is_empty() {
        return "There are no times yet. This adds some, for a profile or for off: doorman schedule <name> mon-fri 09:00-17:00\n"
            .to_string();
    }
    let next = timetable.next_change(now).map(|next| match timetable.at(next) {
        Some(choice) => format!("Next: {}, {choice}\n", End::At(next)),
        None => {
            let (day, time) = next.as_end();
            format!("Next: {day} {time}, what was in use before\n")
        }
    });
    lines + &next.unwrap_or_default()
}

/// The apps that have used the most today come first.
pub fn data_text(activity: &Activity) -> String {
    let mut data: Vec<_> = activity.data.iter().collect();
    data.sort_by_key(|data| Reverse((data.today, data.this_month)));
    let line = |data: &DataUse| format!("{} {}\n", amounts(data), data.app);
    session_text(activity).into_iter().chain(data.into_iter().map(line)).collect()
}

/// Of each app, the hosts that it uses the most. What uses the network right now comes first.
pub fn data_of_hosts_text(activity: &Activity, unit: SpeedUnit) -> String {
    let mut places: Vec<_> = activity.places.iter().collect();
    places.sort_by_key(|PlaceUse { data, .. }| Reverse((data.speed, data.today, data.this_month)));
    let line = |PlaceUse { host, data }: &PlaceUse| {
        let host = host.as_ref().map_or(CALLS.to_string(), Host::to_string);
        format!("{:>12} now {} {host}  {}\n", unit.text_or_zero(data.speed), amounts(data), data.app)
    };
    session_text(activity).into_iter().chain(places.into_iter().map(line)).collect()
}

fn session_text(activity: &Activity) -> Option<String> {
    activity.session.map(|start| format!("This session began at {start}.\n"))
}

fn amounts(DataUse { this_session, today, this_month, .. }: &DataUse) -> String {
    let [session, today, month] = [this_session, today, this_month].map(|bytes| size(*bytes));
    format!("{session:>10} this session {today:>10} today {month:>10} this month ")
}

/// Without their passwords.
pub fn proxies_text(proxies: &[(ProxyName, Proxy)]) -> String {
    let width = proxies.iter().map(|(name, _)| name.to_string().len()).max().unwrap_or_default();
    proxies.iter().map(|(name, proxy)| format!("{:width$}  {proxy}\n", name.to_string())).collect()
}

/// The data of each day, in bytes.
pub fn data_of_days_csv(days: &[DayUse]) -> String {
    let lines = days.iter().map(|DayUse { day, app, bytes }| format!("{day},{},{bytes}\n", cell(app.to_string())));
    ["day,app,bytes\n".to_string()].into_iter().chain(lines).collect()
}

/// The result of `by_country`.
pub fn countries_csv(countries: &[CountrySummary]) -> String {
    let lines = countries.iter().map(|CountrySummary { country, programs, connections, bytes }| {
        let programs: Vec<&str> = programs.iter().copied().collect();
        format!("{},{},{connections},{bytes}\n", country.name(), cell(programs.join(", ")))
    });
    ["country,programs,connections,bytes\n".to_string()].into_iter().chain(lines).collect()
}

/// The result of `rule_uses`.
pub fn rule_uses_text(uses: &[(&Rule, u64, Option<Moment>)]) -> String {
    let line = |count: &str, last: &str, rule: &str| format!("{count:>11}  {last:<10}  {rule}\n");
    let uses = uses.iter().map(|(rule, count, last)| {
        let last = last.map_or("-".to_string(), |last| last.day.to_string());
        line(&count_or_never(*count), &last, &rule.to_string())
    });
    [line("connections", "last", "rule")].into_iter().chain(uses).collect()
}

/// What programs have changed without an approval, the latest last.
pub fn ai_changes_text(changes: &[AiChange]) -> String {
    let line = |change: &AiChange| {
        let AiChange { when, profile, line, .. } = change;
        format!("{when}  {line}  ({profile}, by {})\n", change.program())
    };
    changes.iter().map(line).collect()
}

/// Each streaming site with the addresses that its videos come from.
pub fn streaming_sites_text(list: &[StreamingAddress]) -> String {
    let line = |StreamingAddress { host, is_on, is_added, .. }: &StreamingAddress| {
        format!("  {:<3}  {host}{}\n", if *is_on { "on" } else { "off" }, if *is_added { "  (added)" } else { "" })
    };
    let site = |addresses: &[StreamingAddress]| {
        format!("{}\n{}", addresses[0].site, addresses.iter().map(line).collect::<String>())
    };
    list.chunk_by(|address, next| address.site == next.site).map(site).collect()
}

/// All lists that someone can use, with a star at those in use. The known ones say whether they are in use.
/// What the command says when Doorman removes itself.
pub fn uninstalled_text(everything: bool) -> &'static str {
    if everything {
        "Doorman is gone, with all its rules. Your apps connect directly again.\n"
    } else {
        "Doorman is gone, and your apps connect directly again. Your rules stay in /etc for the next time.\n"
    }
}

pub fn blocklists_text(known: &[(ListSource, bool)], own: &[ListName], status: &[BlocklistStatus]) -> String {
    let is_in_use = |source: &ListSource| known.iter().any(|(other, is_in_use)| *is_in_use && other == source);
    let status_of = |source: &ListSource| status.iter().find(|status| status.source == *source);
    let line = |source: &ListSource, title: &str| {
        let status = status_of(source).filter(|_| is_in_use(source));
        let state = status.map_or(String::new(), |status| format!(": {}", state(status)));
        format!("{} {title}{state}\n", if is_in_use(source) { "*" } else { " " })
    };
    let mut text = String::new();
    for purpose in Purpose::ALL {
        let lists: Vec<(ListSource, String)> = purpose
            .lists()
            .iter()
            .filter_map(|list| Some((list.address.parse().ok()?, format!("{}  {}", list.name, list.address))))
            .collect();
        let chosen: Vec<&ListSource> = lists.iter().map(|(source, _)| source).filter(|list| is_in_use(list)).collect();
        let entries: usize = chosen.iter().filter_map(|list| Some(status_of(list)?.entries)).sum();
        text += &match status_of(&ListSource::Purpose(purpose)).filter(|_| !chosen.is_empty()) {
            Some(status) => format!("* {purpose}: {}\n", without_duplicates(status, entries)),
            None => format!("{} {purpose}\n", if chosen.is_empty() { " " } else { "*" }),
        };
        text += &lists.iter().map(|(source, title)| format!("  {}", line(source, title))).collect::<String>();
    }
    let others = known.iter().map(|(source, _)| source).filter(|source| source.purpose().is_none());
    let own = own.iter().map(|name| ListSource::Own(name.clone()));
    let (in_use, off): (Vec<ListSource>, Vec<ListSource>) = others.cloned().partition(is_in_use);
    let own = own.filter(|name| !in_use.contains(name));
    text += &in_use.iter().chain(&off).map(|source| line(source, &source.to_string())).collect::<String>();
    text += &own.map(|source| line(&source, &source.to_string())).collect::<String>();
    text
}

/// Of a purpose, whose lists have so many entries.
fn without_duplicates(status: &BlocklistStatus, entries: usize) -> String {
    let duplicates = match entries.saturating_sub(status.entries) {
        0 => String::new(),
        1 => ", without 1 duplicate".to_string(),
        duplicates => format!(", without {duplicates} duplicates"),
    };
    let problem = status.problem.as_ref().map_or(String::new(), |problem| format!(" ({problem})"));
    format!("{} {}{duplicates}{problem}", status.entries, if status.entries == 1 { "entry" } else { "entries" })
}

fn state(status: &BlocklistStatus) -> String {
    let BlocklistStatus { source, entries, updated, changed, difference, problem, .. } = status;
    let changed = changed.map_or(String::new(), |changed| format!(", changed {changed}"));
    let difference = difference
        .map_or(String::new(), |Difference { added, removed }| format!(" ({added} added, {removed} removed)"));
    let updated = match (source, updated) {
        (ListSource::Own(_), _) => String::new(),
        (_, None) => ", never checked".to_string(),
        (_, Some(updated)) => format!(", checked {updated}"),
    };
    let problem = problem.as_ref().map_or(String::new(), |problem| format!(" ({problem})"));
    let entries = format!("{entries} {}", if *entries == 1 { "entry" } else { "entries" });
    format!("{entries}{changed}{difference}{updated}{problem}")
}

/// A list, with what each line would have blocked in the last days, and with the lines that Doorman can't use.
pub fn coverage_text(list: &OwnList, coverage: Option<&Coverage>, days: u32) -> String {
    let mut text = String::new();
    match coverage {
        None => text += "Doorman is off, so it can't say what this would have blocked.\n",
        Some(Coverage { connections, covered, lines }) => {
            text += &format!("It covers {covered} of the {connections} connections of the last {days} days.\n\n");
            text += "connections  entry\n";
            for coverage in lines {
                let LineCoverage { line, connections, .. } = coverage;
                let comment = if line.comment.is_empty() { String::new() } else { format!("  # {}", line.comment) };
                text += &format!("{:>11}  {}{comment}\n", count_or_never(*connections as u64), line.text);
                text += &coverage.names().iter().map(|names| format!("{:13}by {names}\n", "")).collect::<String>();
            }
            let others = list.lines().count() - lines.len();
            text += &if others == 0 { String::new() } else { format!("{:13}and {others} others\n", "") };
        }
    }
    for (number, line, mistake) in &list.mistakes {
        text += &format!("Line {number} can't be used: {line}\n  {mistake}\n");
    }
    text
}

fn count_or_never(count: u64) -> String {
    if count == 0 { "never".to_string() } else { count.to_string() }
}
