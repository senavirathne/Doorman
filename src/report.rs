//! What becomes of the log of connections, for a person, an AI or a spreadsheet.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;

use regex_lite::{Regex, RegexBuilder};

use crate::arrange::sort;
use crate::blocklists::title;
use crate::calendar::duration;
use crate::connection_log::short_names;
use crate::words::{OS, PC};
use crate::{
    Action, AppPath, Column, Connection, Countries, Country, Day, Downloaded, Exported, Host, LoggedConnection, Moment,
    OpenTimes, Order, Prompt, ProxyName, Range, Rule, Rules, Signatures, Signer, Speed, SpeedUnit, format_for_ai, size,
};

/// All connections of a program to one destination, unless something else started the program, or Doorman
/// decided otherwise, or they went another way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The latest connection. What it says about itself holds for all, except the address and path.
    pub latest: LoggedConnection,
    /// The host, or else the address. With one line for each domain, it can be the domain or a range.
    pub place: Host,
    pub ports: BTreeSet<u16>,
    /// All that the host had.
    pub addresses: BTreeSet<IpAddr>,
    pub signatures: Signatures,
    pub count: u64,
    pub first: Moment,
    pub last: Moment,
    pub open_times: OpenTimes,
    pub sent: u64,
    pub received: u64,
    pub downloaded: Downloaded,
    /// Right now, in bytes a second.
    pub speed: u64,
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
    /// For a table that someone else reads: names of programs instead of their paths, and no IP addresses or URLs.
    pub without_addresses: bool,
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
                let signer = line.signatures.signer().filter(|signer| !signer.is_verified()).map(Signer::label);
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
            Column::Speed => self.speed_unit.text(line.downloaded.max_speed()).into_iter().collect(),
            Column::Last => {
                let Moment { day, hour, minute, .. } = line.last;
                let texts = [format!("{hour:02}:{minute:02}"), format!("{} {}", day.short(), day.year)];
                texts.into_iter().chain([line.last.to_string()]).collect()
            }
        }
    }

    /// The report's lines in the filter's order. `are_blocked` says for each connection whether Doorman would block it.
    pub fn summarize(
        &self,
        log: impl IntoIterator<Item = LoggedConnection>,
        countries: &Countries,
        exported: &Exported,
        are_blocked: impl FnOnce(&[Connection]) -> Vec<bool>,
    ) -> Vec<Summary> {
        self.select(Lines::of(log, self.by_day).in_order(), countries, exported, are_blocked)
    }

    /// The same for lines that are there already.
    pub(crate) fn select(
        &self,
        mut summaries: Vec<Summary>,
        countries: &Countries,
        exported: &Exported,
        are_blocked: impl FnOnce(&[Connection]) -> Vec<bool>,
    ) -> Vec<Summary> {
        let (Ok(search), Ok(searches)) = (self.search(), self.searches()) else { return Vec::new() };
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
            summaries.retain(|line| line.downloaded.max_speed() * 8 > limit.bits_per_second());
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

/// How many connections each rule has decided, and when the last of them was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleUses(Vec<(u64, Option<Moment>)>);

impl RuleUses {
    pub fn of(rules: &Rules, log: impl IntoIterator<Item = LoggedConnection>) -> Self {
        let mut uses = vec![(0, None); rules.iter().count()];
        for logged in log {
            let Some(deciding) = rules.deciding_rule(&logged.connection()) else { continue };
            if let Some(index) = rules.iter().position(|rule| std::ptr::eq(rule, deciding)) {
                let (count, last) = &mut uses[index];
                (*count, *last) = (*count + 1, (*last).max(Some(logged.start)));
            }
        }
        Self(uses)
    }

    /// Both together. They are about the same rules.
    pub(crate) fn with(self, other: Self) -> Self {
        let none = |uses: &Self, index: usize| uses.0.get(index).copied().unwrap_or_default();
        let both = |index| {
            let ((count, last), (more, latest)) = (none(&self, index), none(&other, index));
            (count + more, last.max(latest))
        };
        Self((0..self.0.len().max(other.0.len())).map(both).collect())
    }

    /// With the rules that they are about. The least used come first.
    pub fn list<'a>(&self, rules: &'a Rules) -> Vec<(&'a Rule, u64, Option<Moment>)> {
        let of = |(index, rule)| {
            let (count, last) = self.0.get(index).copied().unwrap_or_default();
            (rule, count, last)
        };
        let mut uses: Vec<_> = rules.iter().enumerate().map(of).collect();
        uses.sort_by_key(|(_, count, _)| *count);
        uses
    }
}

/// The latest comes first.
pub fn summarize(log: impl IntoIterator<Item = LoggedConnection>) -> Vec<Summary> {
    Lines::of(log, false).in_order()
}

/// A report while connections come in, one after the other. It takes little memory, however many there are.
#[derive(Clone, Default)]
pub(crate) struct Lines {
    by_day: bool,
    /// Where each line is.
    places: HashMap<Key, usize>,
    summaries: Vec<Summary>,
}

/// Connections for which all of this is the same are one line.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    /// None if the lines aren't for single days.
    day: Option<Day>,
    action: Action,
    program: AppPath,
    started_by: String,
    proxy: Option<ProxyName>,
    /// The host, which can have many addresses, or else the address.
    place: Host,
    port: u16,
}

impl Lines {
    pub(crate) fn of(log: impl IntoIterator<Item = LoggedConnection>, by_day: bool) -> Self {
        let mut lines = Self { by_day, ..Self::default() };
        log.into_iter().for_each(|connection| lines.add(connection));
        lines
    }

    fn add(&mut self, connection: LoggedConnection) {
        let LoggedConnection { start, action, program, started_by, proxy, host, address, .. } = &connection;
        let (ip, port) = (address.ip(), address.port());
        let key = Key {
            day: self.by_day.then_some(start.day),
            action: *action,
            program: program.clone(),
            started_by: started_by.clone(),
            proxy: proxy.clone(),
            place: host.clone().map_or(Host::Address(ip), Host::Name),
            port,
        };
        match self.places.get(&key) {
            Some(index) => self.summaries[*index].add(connection),
            None => {
                self.summaries.push(Summary::new(key.place.clone(), connection));
                self.places.insert(key, self.summaries.len() - 1);
            }
        }
    }

    /// The same as if the connections of the other one had come after these.
    pub(crate) fn with(&self, later: Self) -> Vec<Summary> {
        let mut summaries = self.summaries.clone();
        let mut places: Vec<(usize, Key)> = later.places.into_iter().map(|(key, index)| (index, key)).collect();
        places.sort_by_key(|(index, _)| *index);
        for ((_, key), summary) in places.into_iter().zip(later.summaries) {
            match self.places.get(&key) {
                Some(index) => summaries[*index].extend(summary),
                None => summaries.push(summary),
            }
        }
        in_order(summaries)
    }

    pub(crate) fn in_order(self) -> Vec<Summary> {
        in_order(self.summaries)
    }
}

/// The latest comes first.
fn in_order(mut summaries: Vec<Summary>) -> Vec<Summary> {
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
        let key =
            (surroundings(&summary.place), day, summary.latest.action, app, started_by, summary.latest.proxy.clone());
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
                line.extend(summary);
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
    fn new(place: Host, connection: LoggedConnection) -> Self {
        let mut summary = Self {
            place,
            ports: BTreeSet::from([connection.address.port()]),
            addresses: BTreeSet::new(),
            signatures: Signatures::default(),
            count: 0,
            first: connection.start,
            last: connection.start,
            open_times: OpenTimes::default(),
            sent: 0,
            received: 0,
            downloaded: Downloaded::default(),
            speed: 0,
            is_open: false,
            latest: connection.clone(),
        };
        summary.add(connection);
        summary
    }

    /// Another connection of the same program to the same port there.
    fn add(&mut self, connection: LoggedConnection) {
        let start = connection.start;
        self.first = self.first.min(start);
        self.addresses.insert(connection.address.ip());
        connection.signer.iter().for_each(|signer| self.signatures.add(start, signer));
        self.count += 1;
        self.open_times.add(&connection);
        self.sent += connection.sent;
        self.received += connection.received;
        self.downloaded += connection.downloaded();
        self.speed = self.speed.max(connection.speed); // each has that of all connections to the host
        self.is_open |= connection.is_open;
        if start >= self.last {
            (self.latest, self.last) = (connection, start);
        }
    }

    /// What belongs to the same line of a report.
    fn extend(&mut self, other: Self) {
        self.ports.extend(other.ports);
        self.addresses.extend(other.addresses);
        self.signatures.extend(&other.signatures);
        self.count += other.count;
        self.first = self.first.min(other.first);
        self.open_times.extend(&other.open_times);
        self.sent += other.sent;
        self.received += other.received;
        self.downloaded += other.downloaded;
        self.speed += other.speed;
        self.is_open |= other.is_open;
        if other.last > self.last {
            (self.latest, self.last) = (other.latest, other.last);
        }
    }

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

/// What a table has for the speed of downloads, on average and in the fastest second. Nothing if nobody has noted that one.
pub(crate) fn speeds(downloaded: Downloaded) -> [String; 2] {
    let megabits = |bytes: u64| format!("{:.2}", bytes as f64 * 8.0 / 1e6);
    let most = if downloaded.has_max_speed() { megabits(downloaded.most) } else { String::new() };
    [megabits(downloaded.speed()), most]
}

/// The columns of a table for a spreadsheet, and whether they say more than names.
const COLUMNS: [(&str, bool); 20] = [
    ("program", false),
    ("started by", false),
    ("signed by", false),
    ("decision", false),
    ("blocklist", false),
    ("domain", false),
    ("address", true),
    ("country", false),
    ("port", false),
    ("URL", true),
    ("connections", false),
    ("first", false),
    ("last", false),
    ("seconds open", false),
    ("sent bytes", false),
    ("received bytes", false),
    ("Mbit/s while downloading", false),
    ("max Mbit/s", false),
    ("still open", false),
    ("proxy", false),
];

/// What a table with this filter says about each connection.
pub fn columns(filter: &Filter) -> Vec<&'static str> {
    COLUMNS.iter().filter(|(_, is_address)| !(*is_address && filter.without_addresses)).map(|(name, _)| *name).collect()
}

/// A table for a spreadsheet, with commas between its columns.
pub fn csv(filter: &Filter, summaries: &[Summary], countries: &Countries) -> String {
    let mut table = columns(filter).join(",") + "\n";
    for summary in summaries {
        let Summary { latest, place, ports, count, first, last, sent, received, is_open, .. } = summary;
        let address = latest.address.ip();
        let (domain, address) = match place {
            Host::Range(range) => (String::new(), range.to_string()),
            Host::Address(_) => (String::new(), address.to_string()),
            host => (host.to_string(), address.to_string()),
        };
        let (program, started_by) = match filter.without_addresses {
            true => (latest.program.name().to_string(), short_names(&latest.started_by)),
            false => (latest.program.to_string(), latest.started_by.clone()),
        };
        let [average, most] = speeds(summary.downloaded);
        let row = [
            program,
            started_by,
            summary.signatures.signer().map(Signer::label).unwrap_or_default(),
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
            average,
            most,
            if *is_open { "yes" } else { "no" }.to_string(),
            latest.proxy.as_ref().map(ToString::to_string).unwrap_or_default(),
        ];
        let is_there = |(_, is_address): &(&str, bool)| !(*is_address && filter.without_addresses);
        let cells = COLUMNS.iter().zip(row).filter(|(column, _)| is_there(column)).map(|(_, text)| cell(text));
        table += &cells.collect::<Vec<_>>().join(",");
        table.push('\n');
    }
    table
}

pub(crate) fn cell(text: String) -> String {
    if text.contains([',', '"']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// What comes before the table in a chat with an AI. If the filter shows only what was blocked, the question is about that.
pub fn question_for_ai(filter: &Filter) -> String {
    let left_out = match filter.without_addresses {
        true => "Paths and IP addresses are left out. An empty domain stands for an address without a name.\n\n",
        false => "",
    };
    if filter.only == Some(Action::Block) {
        return format!("{}\n{left_out}The connections:\n\n", Prompt::BLOCKED.text());
    }
    format!(
        "These are the connections that programs on my {PC} made or tried to make, as recorded by the firewall \
        Doorman. Each line is one program and one destination. \"started by\" names the programs and scripts \
        that led to it, the nearest first, and is empty if {OS} started it. \"signed by\" is the developer whose \
        certificate the program has, or what {OS} says instead. \"Signature not checked\" and \"Legacy result\" say \
        nothing about the program. \"country\" comes from public records about the address, and can be the \
        company's rather than the server's. \"seconds open\" is how long the program was connected there. HTTPS hides everything of a URL but the host. If a line is about several \
        hosts, such as *.example.com or 203.0.113.0/24, the other columns are about the latest.\n\n\
        1. Which connections are unusual or risky, and why? Look at what started a program, at who signed it, at \
        uploads, at connections that stay open for hours, at addresses without a domain, and at uncommon ports.\n\
        2. What is each program that most people wouldn't know, and why does it connect there?\n\
        3. What could I block without breaking anything, such as ads, trackers and telemetry? Answer that with a \
        block list.\n\n{}\n\n{left_out}The connections:\n\n",
        format_for_ai(),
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
