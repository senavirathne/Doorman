//! What the `doorman` command shows, for people and for AIs.

use std::cmp::Reverse;
use std::fmt;

use crate::blocklists::SUGGESTIONS;
use crate::report::cell;
use crate::{
    Activity, BlocklistStatus, CountrySummary, Coverage, DataUse, DayUse, LimitUse, LineCoverage, ListName, ListSource,
    Moment, OwnList, PlaceUse, Profile, Router, Rule, SpeedUnit, short_names, size,
};

/// What is in use, and what has just happened.
pub struct Status<'a> {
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
        let Some(Activity { questions, recent, data, limit, .. }) = self.activity else {
            return writeln!(
                formatter,
                "Doorman is off, so every app can connect. It would use the profile {profile}."
            );
        };
        writeln!(formatter, "Doorman is on, with the profile {profile}.")?;
        let (today, speed) = (data.iter().map(|data| data.today).sum(), data.iter().map(|data| data.speed).sum());
        writeln!(formatter, "Data: {} today, {} now", size(today), self.speed_unit.text_or_zero(speed))?;
        if let Some(LimitUse { used, limit }) = limit {
            let now = Moment::now();
            writeln!(formatter, "Limit: {} of {} used {}", size(*used), size(limit.bytes), limit.span(now))?;
            limit.until.map_or(Ok(()), |end| writeln!(formatter, "It ends at {}", end.brief(now)))?;
        }
        writeln!(formatter, "Blocklists: {}", list_or(self.blocklists, "none"))?;
        writeln!(formatter, "Network: {}", list_or(self.routers, "none"))?;
        if !questions.is_empty() {
            writeln!(
                formatter,
                "\nDoorman waits for an answer. Allow or block it in the alert on the screen, or with a command such as:"
            )?;
            questions
                .iter()
                .try_for_each(|rule| writeln!(formatter, "  doorman {}", shell_words::join(rule.words())))?;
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

/// All lists that someone can use, with a star at those in use.
/// The first ones say whether they are in use.
pub fn blocklists_text(known: &[(ListSource, bool)], own: &[ListName], status: &[BlocklistStatus]) -> String {
    let mut text = String::new();
    for (source, _) in known.iter().filter(|(_, is_in_use)| *is_in_use) {
        let status = status.iter().find(|status| status.source == *source);
        text += &format!("* {source}{}\n", status.map_or(String::new(), |status| format!(": {}", state(status))));
    }
    let off = known.iter().filter(|(_, is_in_use)| !is_in_use).map(|(source, _)| (source.to_string(), String::new()));
    let own = own.iter().map(|name| (ListSource::Own(name.clone()).to_string(), String::new()));
    let public = SUGGESTIONS.iter().map(|(title, address)| (address.to_string(), format!(" ({title})")));
    let is_in_use = |source: &String| known.iter().any(|(other, is_in_use)| *is_in_use && other.to_string() == *source);
    for (source, title) in off.chain(own).chain(public).filter(|(source, _)| !is_in_use(source)) {
        text += &format!("  {source}{title}\n");
    }
    text
}

fn state(BlocklistStatus { source, entries, updated, problem }: &BlocklistStatus) -> String {
    let updated = match (source, updated) {
        (ListSource::Own(_), _) => String::new(),
        (_, None) => ", never updated".to_string(),
        (_, Some(updated)) => format!(", updated {updated}"),
    };
    let problem = problem.as_ref().map_or(String::new(), |problem| format!(" ({problem})"));
    format!("{entries} {}{updated}{problem}", if *entries == 1 { "entry" } else { "entries" })
}

/// A list, with what each line would have blocked in the last days, and with the lines that Doorman can't use.
pub fn coverage_text(list: &OwnList, coverage: Option<&Coverage>, days: u16) -> String {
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
