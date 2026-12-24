//! What becomes of the log of connections, for a person, an AI or a spreadsheet.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use regex_lite::{Regex, RegexBuilder};

use crate::arrange::sort;
use crate::blocklists::title;
use crate::calendar::duration;
use crate::{
    Action, AppPath, AveragedOver, Column, Connection, Countries, Country, DownloadSpeed, Downloaded, Exported, Host,
    LoggedConnection, Moment, OpenTimes, Order, Range, Rule, Rules, Signer, Speed, SpeedUnit, format_for_ai, size,
};

/// All connections of a program to one destination, unless something else started the program, or Doorman
/// decided otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The latest connection. What it says about itself holds for all, except the address and path.
    pub latest: LoggedConnection,
    /// The host, or else the address. With one line for each domain, it can be the domain or a range.
    pub place: Host,
    pub ports: BTreeSet<u16>,
    pub count: u64,
    pub first: Moment,
    pub last: Moment,
    pub open_times: OpenTimes,
    pub sent: u64,
    pub received: u64,
    pub downloaded: Downloaded,
    /// The highest one of any connection.
    pub top_speed: DownloadSpeed,
    pub speed: DownloadSpeed,
    pub is_open: bool,
}

/// Which connections a report is about, and how it puts them together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Only programs and destinations with this text, whatever the case.
    pub search: String,
    /// Takes the text as a regular expression. With a `!` in front, it is about what doesn't match.
    pub is_regex: bool,
    /// Regular expressions for what single columns show. A line has to match all of them.
    pub columns: Vec<(Column, String)>,
    pub country: Option<Country>,
    /// What the speed of a download is: the highest average over so many seconds, or else the average over all seconds in
    /// which something downloaded.
    pub speed_over: Option<AveragedOver>,
    pub speed_unit: SpeedUnit,
    /// Only downloads whose speed is above this.
    pub faster_than: Option<Speed>,
    pub without_browsers: bool,
    /// Only what Doorman has allowed, and would still allow, or only what it has blocked.
    pub only: Option<Action>,
    /// Leaves out what was in an export before.
    pub without_exported: bool,
    /// Has one line for each app and domain.
    pub by_domain: bool,
    /// Has lines of their own for each day.
    pub by_day: bool,
    pub order: Order,
}

/// What a filter looks for.
enum Search {
    Text(String),
    Regex(Regex),
    Without(Regex),
}

impl Search {
    /// With a `!` in front, it is for what doesn't match.
    fn regex(pattern: &str) -> Result<Self, String> {
        let (pattern, search) = match pattern.strip_prefix('!') {
            Some(pattern) => (pattern, Self::Without as fn(Regex) -> Self),
            None => (pattern, Self::Regex as fn(Regex) -> Self),
        };
        let regex = RegexBuilder::new(pattern).case_insensitive(true).build();
        regex.map(search).map_err(|error| format!("“{pattern}” isn’t a regular expression: {error}."))
    }

    /// A regular expression can also be about several of the texts.
    fn finds(&self, texts: &[String]) -> bool {
        let matches = |regex: &Regex| texts.iter().any(|text| regex.is_match(text)) || regex.is_match(&texts.join(" "));
        match self {
            Self::Text(wanted) => texts.iter().any(|text| text.to_lowercase().contains(wanted)),
            Self::Regex(regex) => matches(regex),
            Self::Without(regex) => !matches(regex),
        }
    }
}

impl Filter {
    /// What is wrong with the regular expression. Then the report is empty.
    pub fn problem(&self) -> Option<String> {
        self.search().err().or_else(|| self.searches().err())
    }

    fn search(&self) -> Result<Search, String> {
        if self.is_regex { Search::regex(&self.search) } else { Ok(Search::Text(self.search.to_lowercase())) }
    }

    /// Those for single columns.
    fn searches(&self) -> Result<Vec<(Column, Search)>, String> {
        self.columns.iter().map(|(column, pattern)| Ok((*column, Search::regex(pattern)?))).collect()
    }

    /// What a column shows about a line.
    fn texts(&self, column: Column, line: &Summary, countries: &Countries) -> Vec<String> {
        let latest = &line.latest;
        match column {
            Column::Program => {
                let signer = (latest.signer == Some(Signer::Nobody)).then(|| "not signed".to_string());
                let names = [latest.program.name().to_string(), latest.program.to_string(), latest.started_by.clone()];
                names.into_iter().chain(signer).collect()
            }
            Column::Site => {
                let list = latest.list.as_deref().map(|list| format!(" by {}", title(list))).unwrap_or_default();
                let blocked = (latest.action == Action::Block).then(|| format!("Blocked{list}"));
                let place = [line.place.to_string(), latest.address.to_string()];
                place.into_iter().chain(latest.url()).chain(blocked).collect()
            }
            Column::Country => line.country(countries).map(|country| country.name().to_string()).into_iter().collect(),
            Column::Times => vec![line.count.to_string()],
            Column::Duration => line.open_times.seconds().map(duration).into_iter().collect(),
            Column::Data => vec![size(line.sent), size(line.received)],
            Column::Speed => {
                self.speed_unit.text(speed(line.downloaded, line.top_speed, self.speed_over)).into_iter().collect()
            }
            Column::Last => {
                let Moment { hour, minute, .. } = line.last;
                vec![format!("{hour:02}:{minute:02}"), line.last.to_string()]
            }
        }
    }

    /// The report's lines in the filter's order. `are_blocked` says for each connection whether Doorman would block it.
    pub fn summarize(
        &self,
        log: &[LoggedConnection],
        countries: &Countries,
        exported: &Exported,
        are_blocked: impl FnOnce(&[Connection]) -> Vec<bool>,
    ) -> Vec<Summary> {
        let (Ok(search), Ok(searches)) = (self.search(), self.searches()) else { return Vec::new() };
        let mut summaries = lines(log, self.by_day);
        summaries.retain(|summary| self.includes(&summary.latest, &search, countries));
        if self.without_exported {
            exported.leave_out(&mut summaries);
        }
        if self.only == Some(Action::Block) {
            summaries.retain(|summary| summary.latest.action == Action::Block);
        } else if self.only == Some(Action::Allow) {
            let connections: Vec<Connection> = summaries.iter().map(|summary| summary.latest.connection()).collect();
            let mut are_blocked = are_blocked(&connections).into_iter();
            summaries.retain(|summary| {
                let is_blocked = are_blocked.next().unwrap_or_default();
                !is_blocked && summary.latest.action == Action::Allow
            });
        }
        let mut summaries = if self.by_domain { by_domain(summaries, self.by_day) } else { summaries };
        if let Some(limit) = self.faster_than {
            let bits = |line: &Summary| speed(line.downloaded, line.top_speed, self.speed_over) * 8;
            summaries.retain(|line| bits(line) > limit.bits_per_second());
        }
        let finds =
            |line: &Summary, (column, search): &(Column, Search)| search.finds(&self.texts(*column, line, countries));
        summaries.retain(|line| searches.iter().all(|search| finds(line, search)));
        sort(&mut summaries, countries, self);
        summaries
    }

    fn includes(&self, connection: &LoggedConnection, search: &Search, countries: &Countries) -> bool {
        let LoggedConnection { program, started_by, host, address, .. } = connection;
        let host = host.as_ref().map(ToString::to_string).unwrap_or_default();
        search.finds(&[started_by.clone(), program.to_string(), host, address.to_string()])
            && !(self.without_browsers && is_browser(program))
            && (self.country.is_none() || self.country == countries.find(address.ip()))
    }
}

/// How many connections each rule decided, and when the last of them was. The least used come first.
pub fn rule_uses<'a>(rules: &'a Rules, log: &[LoggedConnection]) -> Vec<(&'a Rule, u64, Option<Moment>)> {
    let mut uses: Vec<(&Rule, u64, Option<Moment>)> = rules.iter().map(|rule| (rule, 0, None)).collect();
    for logged in log {
        let Some(rule) = rules.deciding_rule(&logged.connection()) else { continue };
        if let Some((_, count, last)) = uses.iter_mut().find(|(other, ..)| std::ptr::eq(*other, rule)) {
            *count += 1;
            *last = (*last).max(Some(logged.start));
        }
    }
    uses.sort_by_key(|(_, count, _)| *count);
    uses
}

/// The latest comes first.
pub fn summarize(log: &[LoggedConnection]) -> Vec<Summary> {
    lines(log, false)
}

fn lines(log: &[LoggedConnection], by_day: bool) -> Vec<Summary> {
    let mut places = HashMap::new();
    let mut summaries: Vec<Summary> = Vec::new();
    for connection in log {
        let LoggedConnection { start, action, program, started_by, host, address, sent, received, .. } = connection;
        // A host can have many addresses.
        let place = host.clone().map_or(Host::Address(address.ip()), Host::Name);
        let day = by_day.then_some(start.day);
        let index =
            places.entry((day, action, program, started_by, place.clone(), address.port())).or_insert_with(|| {
                let (first, last) = (*start, *start);
                summaries.push(Summary {
                    latest: connection.clone(),
                    place,
                    ports: BTreeSet::from([address.port()]),
                    count: 0,
                    first,
                    last,
                    open_times: OpenTimes::default(),
                    sent: 0,
                    received: 0,
                    downloaded: Downloaded::default(),
                    top_speed: DownloadSpeed::default(),
                    speed: DownloadSpeed::default(),
                    is_open: false,
                });
                summaries.len() - 1
            });
        let summary = &mut summaries[*index];
        if *start >= summary.last {
            (summary.latest, summary.last) = (connection.clone(), *start);
        }
        summary.first = summary.first.min(*start);
        summary.count += 1;
        summary.open_times.add(connection);
        summary.sent += sent;
        summary.received += received;
        summary.downloaded += connection.downloaded();
        summary.top_speed = summary.top_speed.max(connection.top_speed);
        summary.speed = summary.speed.max(connection.speed); // each has that of all connections to the host
        summary.is_open |= connection.is_open;
    }
    summaries.sort_by_key(|summary| Reverse(summary.last));
    summaries
}

/// The connections to a country.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountrySummary<'a> {
    pub country: Country,
    pub programs: BTreeSet<&'a str>,
    pub connections: u64,
    pub bytes: u64,
}

/// The country with the most connections comes first. Addresses that aren't in any, such as at home, are left out.
pub fn by_country<'a>(summaries: &'a [Summary], countries: &Countries) -> Vec<CountrySummary<'a>> {
    let mut places = BTreeMap::<Country, CountrySummary>::new();
    for Summary { latest, count, sent, received, .. } in summaries {
        if let Some(country) = countries.find(latest.address.ip()) {
            let new = CountrySummary { country, programs: BTreeSet::new(), connections: 0, bytes: 0 };
            let place = places.entry(country).or_insert(new);
            place.programs.insert(latest.program.name());
            place.connections += count;
            place.bytes += sent + received;
        }
    }
    let mut places: Vec<CountrySummary> = places.into_values().collect();
    places.sort_by_key(|place| Reverse(place.connections));
    places
}

/// Puts each app's hosts of one domain on one line, whichever of its helpers connected.
fn by_domain(summaries: Vec<Summary>, by_day: bool) -> Vec<Summary> {
    let mut places = HashMap::new();
    let mut lines: Vec<Summary> = Vec::new();
    for mut summary in summaries {
        let (app, started_by) = summary.origin();
        (summary.latest.program, summary.latest.started_by) = (app.clone(), started_by.clone());
        let day = by_day.then_some(summary.last.day);
        let key = (surroundings(&summary.place), day, summary.latest.action, app, started_by);
        match places.get(&key) {
            None => {
                places.insert(key, lines.len());
                lines.push(summary);
            }
            Some(&index) => {
                let line = &mut lines[index];
                if line.place != summary.place {
                    line.place = key.0;
                }
                line.ports.extend(summary.ports);
                line.count += summary.count;
                line.first = line.first.min(summary.first);
                line.open_times.extend(&summary.open_times);
                line.sent += summary.sent;
                line.received += summary.received;
                line.downloaded += summary.downloaded;
                line.speed = line.speed + summary.speed;
                line.top_speed = line.top_speed.max(summary.top_speed).max(line.speed);
                line.is_open |= summary.is_open;
            }
        }
    }
    lines
}

/// The domain that a host belongs to, or the range of an address. A domain is what someone can register, so it is
/// `example.co.uk` rather than `co.uk`, and a customer of a large network has one too.
pub(crate) fn surroundings(place: &Host) -> Host {
    match place {
        Host::Name(name) => {
            psl::domain_str(name.as_str()).and_then(|domain| domain.parse().ok()).map_or(place.clone(), Host::Domain)
        }
        // The smallest networks on the internet
        Host::Address(address) => {
            Range::new(*address, if address.is_ipv4() { 24 } else { 48 }).map_or(place.clone(), Host::Range)
        }
        place => place.clone(),
    }
}

impl Summary {
    /// The one that the latest connection went to.
    pub(crate) fn country(&self, countries: &Countries) -> Option<Country> {
        countries.find(self.latest.address.ip())
    }

    /// Whose connections they are, and what started that. A helper counts as its app.
    pub(crate) fn origin(&self) -> (AppPath, String) {
        let app = self.latest.program.bundle();
        let is_inside = |part: &&str| part.parse().is_ok_and(|program| app.contains(&program));
        let started_by: Vec<&str> = self.latest.started_by.split(" < ").skip_while(is_inside).collect();
        let started_by = started_by.join(" < ");
        (app, started_by)
    }
}

/// In bytes a second, as `Filter::speed_over` says.
pub(crate) fn speed(downloaded: Downloaded, top_speed: DownloadSpeed, over: Option<AveragedOver>) -> u64 {
    over.map_or(downloaded.speed(), |over| top_speed.over(over))
}

/// The title and the number of the column with `speed`.
pub(crate) fn speed_title(over: Option<AveragedOver>) -> String {
    over.map_or("Mbit/s while downloading".to_string(), |over| format!("highest Mbit/s over {over} s"))
}

pub(crate) fn megabits(bytes: u64) -> String {
    format!("{:.2}", bytes as f64 * 8.0 / 1e6)
}

/// A table for a spreadsheet, with commas between its columns.
pub fn csv(summaries: &[Summary], countries: &Countries, speed_over: Option<AveragedOver>) -> String {
    let mut table = format!(
        "program,started by,signed by,decision,blocklist,domain,address,country,port,URL,connections,first,last,\
        seconds open,sent bytes,received bytes,{},still open\n",
        speed_title(speed_over)
    );
    for summary in summaries {
        let Summary { latest, place, ports, count, first, last, sent, received, is_open, .. } = summary;
        let address = latest.address.ip();
        let (domain, address) = match place {
            Host::Range(range) => (String::new(), range.to_string()),
            Host::Address(_) => (String::new(), address.to_string()),
            host => (host.to_string(), address.to_string()),
        };
        let row = [
            latest.program.to_string(),
            latest.started_by.clone(),
            latest.signer.as_ref().map(ToString::to_string).unwrap_or_default(),
            latest.action.to_string(),
            latest.list.clone().unwrap_or_default(),
            domain,
            address,
            summary.country(countries).map_or("", Country::name).to_string(),
            ports.iter().map(ToString::to_string).collect::<Vec<_>>().join(" "),
            latest.url().unwrap_or_default(),
            count.to_string(),
            first.to_string(),
            last.to_string(),
            summary.open_times.seconds().map(|seconds| seconds.to_string()).unwrap_or_default(),
            sent.to_string(),
            received.to_string(),
            megabits(speed(summary.downloaded, summary.top_speed, speed_over)),
            if *is_open { "yes" } else { "no" }.to_string(),
        ];
        table += &row.map(cell).join(",");
        table.push('\n');
    }
    table
}

pub(crate) fn cell(text: String) -> String {
    if text.contains([',', '"']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// Text to paste into a chat with an AI.
pub fn question_for_ai(summaries: &[Summary], countries: &Countries, speed_over: Option<AveragedOver>) -> String {
    format!(
        "These are the connections that programs on my Mac made or tried to make, as recorded by the firewall \
        Doorman. Each line is one program and one destination. \"started by\" names the programs and scripts \
        that led to it, the nearest first, and is empty if macOS started it. \"signed by\" is the developer whose \
        certificate the program has. \"country\" comes from public records about the address, and can be the \
        company's rather than the server's. \"seconds open\" is how long the program was connected there. HTTPS hides everything of a URL but the host. If a line is about several \
        hosts, such as *.example.com or 203.0.113.0/24, the other columns are about the latest.\n\n\
        1. Which connections are unusual or risky, and why? Look at what started a program, at who signed it, at \
        uploads, at connections that stay open for hours, at addresses without a domain, and at uncommon ports.\n\
        2. What is each program that most people wouldn't know, and why does it connect there?\n\
        3. What could I block without breaking anything, such as ads, trackers and telemetry? Answer that with a \
        block list.\n\n{}\n\nThe connections:\n\n{}",
        format_for_ai(),
        csv(summaries, countries, speed_over)
    )
}

/// Its connections say which sites someone visits, rather than something about the program.
pub fn is_browser(program: &AppPath) -> bool {
    const BROWSERS: [&str; 14] = [
        "Arc",
        "Brave Browser",
        "Chromium",
        "Dia",
        "DuckDuckGo",
        "Firefox",
        "Google Chrome",
        "Microsoft Edge",
        "Opera",
        "Orion",
        "Safari",
        "Tor Browser",
        "Vivaldi",
        "Zen",
    ];
    BROWSERS.contains(&program.name())
}
