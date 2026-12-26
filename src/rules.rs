use std::error::Error;
use std::fmt;
use std::str::FromStr;

use crate::limit::with_part;
use crate::rule::specificity;
use crate::{
    Action, App, Choice, Command, Connection, Country, Destination, End, Host, Invalid, Kind, Limit, Moment, Network,
    Part, Pause, ProfileName, ProxyPlace, ProxyRule, Rule, Schedule, Speed, SpeedLimit, Subject,
};

/// The text of a rules file, with its comments. The order of the rules doesn't matter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules(Vec<Line>);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Rule(Rule),
    /// When Doorman uses these rules by itself.
    Times(Schedule),
    /// Where Doorman uses these rules by itself.
    Network(Network),
    /// How much of this part of the data may be used under these rules.
    Limit(Part, Limit),
    Speed(SpeedLimit),
    /// For the videos of all streaming sites together.
    Streaming(Speed),
    Pause(Pause),
    Proxy(ProxyRule),
    /// A comment or a blank line.
    Note(String),
}

/// A line that is neither a rule, a comment nor blank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidLine {
    pub(crate) number: usize,
    text: String,
}

impl Rules {
    /// What the most specific matching rule says, or None if no rule matches.
    pub fn decide(&self, connection: &Connection) -> Option<Action> {
        self.deciding_rule(connection).map(|rule| rule.action)
    }

    /// Whether each of the connections would be blocked now, given what the entries of blocklists are about that cover
    /// them.
    pub fn block(&self, connections: &[Connection], listed: &[Option<Subject>]) -> Vec<bool> {
        let listed = listed.iter().copied().chain(std::iter::repeat(None));
        let decide = |(connection, subject): (&Connection, Option<Subject>)| match subject {
            Some(subject) => Some(self.decide_listed(connection, subject)),
            None => self.decide(connection),
        };
        connections.iter().zip(listed).map(decide).map(|action| action == Some(Action::Block)).collect()
    }

    /// What happens to a connection that a blocklist covers. A rule comes first if it names a host, or the program
    /// if that is what the list is about.
    pub fn decide_listed(&self, connection: &Connection, subject: Subject) -> Action {
        let names_program = |rule: &Rule| subject == Subject::Program && rule.app != App::Any;
        let comes_first = |rule: &&Rule| rule.destination.host != Host::Any || names_program(rule);
        self.deciding_rule(connection).filter(comes_first).map_or(Action::Block, |rule| rule.action)
    }

    /// The most specific rule that matches.
    pub fn deciding_rule(&self, connection: &Connection) -> Option<&Rule> {
        let matching = self.iter().filter(|rule| rule.matches(connection));
        matching.max_by_key(|rule| (rule.specificity(), rule.action))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.0.iter().filter_map(|line| if let Line::Rule(rule) = line { Some(rule) } else { None })
    }

    /// When Doorman uses these rules by itself.
    pub fn schedules(&self) -> impl Iterator<Item = &Schedule> {
        self.0.iter().filter_map(|line| if let Line::Times(schedule) = line { Some(schedule) } else { None })
    }

    /// One that is there already stays as it is.
    pub fn add_schedule(&mut self, new: Schedule) {
        if self.schedules().all(|schedule| *schedule != new) {
            self.0.push(Line::Times(new));
        }
    }

    /// Says whether there were any.
    pub fn remove_schedules(&mut self, is_unwanted: impl Fn(&Schedule) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Times(schedule) if is_unwanted(schedule)));
        self.0.len() < before
    }

    /// How much data may be used under these rules, by each app or with each site that has a limit, or in all.
    pub fn limits(&self) -> impl Iterator<Item = (&Part, &Limit)> {
        self.0.iter().filter_map(|line| if let Line::Limit(part, limit) = line { Some((part, limit)) } else { None })
    }

    /// How much data may be used in all.
    pub fn limit(&self) -> Option<Limit> {
        self.limits().find(|(part, _)| part.is_everything()).map(|(_, limit)| *limit)
    }

    /// Says whether there was one.
    pub fn set_limit(&mut self, part: &Part, limit: Option<Limit>) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Limit(other, _) if other == part));
        let was_there = self.0.len() < before;
        self.0.extend(limit.map(|limit| Line::Limit(part.clone(), limit)));
        was_there
    }

    pub fn speed_limits(&self) -> impl Iterator<Item = &SpeedLimit> {
        self.0.iter().filter_map(|line| if let Line::Speed(limit) = line { Some(limit) } else { None })
    }

    /// The speed limits that hold for the connection: the most specific one for its host, and the most specific one for
    /// all connections of its app, which counts this one too. They say nothing about whether the connection is allowed.
    /// The hosts of streaming sites have the speed for them, unless there is another limit for exactly that host.
    pub fn speed_limits_for(&self, connection: &Connection, streaming: &[Host]) -> Vec<SpeedLimit> {
        let of_streaming = self.streaming_speed().into_iter().flat_map(|speed| {
            let everywhere = |host: &Host| Destination { host: host.clone(), port: None };
            streaming.iter().map(move |host| SpeedLimit { app: App::Any, destination: everywhere(host), speed })
        });
        let covers = |limit: &SpeedLimit| limit.app.includes(&connection.app) && limit.destination.includes(connection);
        let limits = of_streaming.chain(self.speed_limits().cloned()).filter(covers);
        let is_for_all = |limit: &SpeedLimit| limit.destination == Destination::EVERYTHING;
        let (for_all, for_host): (Vec<_>, Vec<_>) = limits.partition(is_for_all);
        let most_specific = |limits: Vec<SpeedLimit>| {
            limits.into_iter().max_by_key(|limit| specificity(&limit.app, &limit.destination)) // the last one of equals
        };
        [for_host, for_all].into_iter().filter_map(most_specific).collect()
    }

    /// How fast the videos of streaming sites may be.
    pub fn streaming_speed(&self) -> Option<Speed> {
        self.0.iter().find_map(|line| if let Line::Streaming(speed) = line { Some(*speed) } else { None })
    }

    pub fn set_streaming_speed(&mut self, speed: Option<Speed>) {
        self.0.retain(|line| !matches!(line, Line::Streaming(_)));
        self.0.extend(speed.map(Line::Streaming));
    }

    /// Adds a speed limit, in place of any other for the same app and destination.
    pub fn add_speed_limit(&mut self, new: SpeedLimit) {
        self.remove_speed_limit(&new.app, &new.destination);
        self.0.push(Line::Speed(new));
    }

    /// Says whether there was one.
    pub fn remove_speed_limit(&mut self, app: &App, destination: &Destination) -> bool {
        let before = self.0.len();
        self.0.retain(
            |line| !matches!(line, Line::Speed(limit) if limit.app == *app && limit.destination == *destination),
        );
        self.0.len() < before
    }

    pub fn pauses(&self) -> impl Iterator<Item = &Pause> {
        self.0.iter().filter_map(|line| if let Line::Pause(pause) = line { Some(pause) } else { None })
    }

    /// Adds a pause, in place of any other for the same app and destination.
    pub fn add_pause(&mut self, new: Pause) {
        self.remove_pause(&new.app, &new.destination);
        self.0.push(Line::Pause(new));
    }

    /// Says whether there was one.
    pub fn remove_pause(&mut self, app: &App, destination: &Destination) -> bool {
        let before = self.0.len();
        self.0.retain(
            |line| !matches!(line, Line::Pause(pause) if pause.app == *app && pause.destination == *destination),
        );
        self.0.len() < before
    }

    pub fn proxy_rules(&self) -> impl Iterator<Item = &ProxyRule> {
        self.0.iter().filter_map(|line| if let Line::Proxy(rule) = line { Some(rule) } else { None })
    }

    /// The narrowest one. The country is that of the server.
    pub fn proxy_rule_for(&self, connection: &Connection, country: Option<Country>) -> Option<&ProxyRule> {
        let covering = self.proxy_rules().filter(|rule| rule.covers(connection, country));
        covering.max_by_key(|rule| rule.specificity())
    }

    /// Adds one, in place of any other for the same app and place.
    pub fn add_proxy_rule(&mut self, new: ProxyRule) {
        self.remove_proxy_rule(&new.app, &new.place);
        self.0.push(Line::Proxy(new));
    }

    /// Says whether there was one.
    pub fn remove_proxy_rule(&mut self, app: &App, place: &ProxyPlace) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Proxy(rule) if rule.app == *app && rule.place == *place));
        self.0.len() < before
    }

    /// Where Doorman uses these rules by itself.
    pub fn networks(&self) -> impl Iterator<Item = &Network> {
        self.0.iter().filter_map(|line| if let Line::Network(network) = line { Some(network) } else { None })
    }

    pub fn add_network(&mut self, network: Network) {
        self.0.push(Line::Network(network));
    }

    /// Says whether there were any.
    pub fn remove_networks(&mut self, is_unwanted: impl Fn(&Network) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Network(network) if is_unwanted(network)));
        self.0.len() < before
    }

    /// The rule for exactly this app and destination that is in force, if there is one.
    pub fn find(&self, app: &App, destination: &Destination) -> Option<&Rule> {
        let same = self.iter().filter(|rule| rule.app == *app && rule.destination == *destination);
        same.max_by_key(|rule| (rule.until.is_some(), rule.action))
    }

    /// What the rule for every app and every destination makes of these rules.
    pub fn kind(&self) -> Kind {
        match self.find(&App::Any, &Destination { host: Host::Any, port: None }).map(|rule| rule.action) {
            Some(Action::Allow) => Kind::BlockList,
            Some(Action::Block) => Kind::AllowList,
            None => Kind::Ask,
        }
    }

    /// Changes what happens to connections that no other rule covers.
    pub fn set_kind(&mut self, kind: Kind) {
        let everything = Destination { host: Host::Any, port: None };
        let action = match kind {
            Kind::BlockList => Action::Allow,
            Kind::AllowList => Action::Block,
            Kind::Ask => {
                self.remove(&App::Any, &everything);
                return;
            }
        };
        self.add(Rule { action, app: App::Any, destination: everything, until: None });
    }

    /// Adds a rule, in place of any other for the same app and destination. But one that ends leaves the one
    /// that doesn't, which then applies again.
    pub fn add(&mut self, new: Rule) {
        let is_same = |rule: &Rule| rule.app == new.app && rule.destination == new.destination;
        self.remove_where(|rule| is_same(rule) && (new.until.is_none() || rule.until.is_some()));
        self.0.push(Line::Rule(new));
    }

    /// Removes the rules for exactly this app and destination. Says whether there were any.
    pub fn remove(&mut self, app: &App, destination: &Destination) -> bool {
        self.remove_where(|rule| rule.app == *app && rule.destination == *destination)
    }

    /// Removes only this one. Says whether it was there.
    pub fn remove_rule(&mut self, rule: &Rule) -> bool {
        self.remove_where(|other| other == rule)
    }

    /// Adds a line of the file. What can be there only once, such as the speed of a site, takes the place of the same
    /// before it. Of two rules, both stay, because their order says nothing.
    fn read(&mut self, line: &str) -> Result<(), Invalid> {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            self.0.push(Line::Note(line.to_string()));
            return Ok(());
        }
        match line.trim().split_once(' ') {
            Some(("use", occasion)) => match occasion.split_once(' ') {
                Some(("network", network)) => self.add_network(network.parse()?),
                _ => self.add_schedule(occasion.parse()?),
            },
            Some(("limit", limit)) => {
                let (part, limit) = with_part(limit)?;
                self.set_limit(&part, Some(limit));
            }
            Some(("slow", limit)) => match limit.strip_prefix("streaming to ") {
                Some(speed) => self.set_streaming_speed(Some(speed.parse()?)),
                None => self.add_speed_limit(limit.parse()?),
            },
            Some(("pause", pause)) => self.add_pause(pause.parse()?),
            Some(("proxy", rule)) => self.add_proxy_rule(rule.parse()?),
            _ => self.0.push(Line::Rule(line.parse()?)),
        }
        Ok(())
    }

    /// Without what has ended. The start of a limit goes too if it no longer matters.
    pub(crate) fn without_past(mut self, now: Moment) -> Self {
        self.0.retain(|line| match line {
            Line::Rule(rule) => !matches!(rule.until, Some(End::At(end)) if end <= now),
            Line::Times(schedule) => !schedule.has_ended(now),
            Line::Limit(_, limit) => !limit.has_ended(now),
            _ => true,
        });
        for line in &mut self.0 {
            if let Line::Limit(_, limit) = line {
                limit.from = limit.start(now.day);
            }
        }
        self
    }

    /// The commands that make those of a profile out of these: first what to take away, and then what to add.
    pub(crate) fn commands_to(&self, new: &Self, profile: &ProfileName) -> [Vec<Command>; 2] {
        let mut old = self.clone();
        let is_kind = |rule: &Rule| rule.app == App::Any && rule.destination == Destination::EVERYTHING;
        let has_kind_for_now = new.iter().any(|rule| is_kind(rule) && rule.until.is_some());
        let mut away = Vec::new();
        if old.kind() != new.kind() && !has_kind_for_now {
            old.set_kind(new.kind());
            away.push(Command::ChangeKind(profile.clone(), new.kind()));
        }
        let mut added: Vec<&Line> = new.0.iter().filter(|line| !old.0.contains(line)).collect();
        added.sort_by_key(|line| matches!(line, Line::Rule(Rule { until: Some(_), .. }))); // one without an end replaces it
        let gone = old.0.iter().filter(|line| !new.0.contains(line));
        let gone = gone.filter(|line| !added.iter().any(|new| new.replaces(line)));
        away.extend(gone.filter_map(|line| line.removal(profile)));
        [away, added.into_iter().filter_map(|line| line.addition(profile)).collect()]
    }

    /// Says whether there were any.
    pub fn remove_where(&mut self, is_unwanted: impl Fn(&Rule) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Rule(rule) if is_unwanted(rule)));
        self.0.len() < before
    }
}

impl Line {
    /// The command that adds it to a profile. None for a comment.
    fn addition(&self, profile: &ProfileName) -> Option<Command> {
        let profile = profile.clone();
        Some(match self {
            Self::Rule(rule) => Command::Add(rule.clone()),
            Self::Times(schedule) => Command::AddSchedule(Choice::Profile(profile), schedule.clone()),
            Self::Network(Network { router, name }) => Command::AddNetwork(profile, name.clone(), Some(*router)),
            Self::Limit(part, limit) => Command::Limit(profile, part.clone(), Some((*limit).into())),
            Self::Speed(limit) => Command::Slow(vec![limit.clone()]),
            Self::Streaming(speed) => Command::SlowStreaming(Some(*speed)),
            Self::Pause(pause) => Command::Pause(vec![pause.clone()]),
            Self::Proxy(rule) => Command::UseProxy(vec![rule.clone()]),
            Self::Note(_) => return None,
        })
    }

    fn removal(&self, profile: &ProfileName) -> Option<Command> {
        let profile = profile.clone();
        Some(match self {
            Self::Rule(rule) => Command::RemoveRule(rule.clone()),
            Self::Times(schedule) => Command::RemoveSchedule(Choice::Profile(profile), Some(schedule.clone())),
            Self::Network(network) => Command::RemoveNetwork(profile, network.name.clone()),
            Self::Limit(part, _) => Command::Limit(profile, part.clone(), None),
            Self::Speed(limit) => Command::FullSpeed(limit.app.clone(), vec![limit.destination.clone()]),
            Self::Streaming(_) => Command::SlowStreaming(None),
            Self::Pause(pause) => Command::Unpause(pause.app.clone(), vec![pause.destination.clone()]),
            Self::Proxy(rule) => Command::ForgetProxy(rule.app.clone(), vec![rule.place.clone()]),
            Self::Note(_) => return None,
        })
    }

    /// Whether adding this one takes the other away, such as another speed of the same site.
    fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Speed(new), Self::Speed(old)) => (&new.app, &new.destination) == (&old.app, &old.destination),
            (Self::Pause(new), Self::Pause(old)) => (&new.app, &new.destination) == (&old.app, &old.destination),
            (Self::Limit(new, _), Self::Limit(old, _)) => new == old,
            (Self::Proxy(new), Self::Proxy(old)) => (&new.app, &new.place) == (&old.app, &old.place),
            (Self::Streaming(_), Self::Streaming(_)) => true,
            _ => false,
        }
    }
}

impl FromStr for Rules {
    type Err = InvalidLine;

    fn from_str(text: &str) -> Result<Self, InvalidLine> {
        let mut rules = Self::default();
        for (index, line) in text.lines().enumerate() {
            rules.read(line).map_err(|_| InvalidLine { number: index + 1, text: line.to_string() })?;
        }
        Ok(rules)
    }
}

impl fmt::Display for Rules {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.iter().try_for_each(|line| match line {
            Line::Rule(rule) => writeln!(formatter, "{rule}"),
            Line::Times(schedule) => writeln!(formatter, "use {}", schedule.line()),
            Line::Network(network) => writeln!(formatter, "use network {network}"),
            Line::Limit(part, limit) if part.is_everything() => writeln!(formatter, "limit {limit}"),
            Line::Limit(part, limit) => writeln!(formatter, "limit {part} {limit}"),
            Line::Speed(limit) => writeln!(formatter, "slow {limit}"),
            Line::Streaming(speed) => writeln!(formatter, "slow streaming to {speed}"),
            Line::Pause(pause) => writeln!(formatter, "pause {pause}"),
            Line::Proxy(rule) => writeln!(formatter, "proxy {rule}"),
            Line::Note(text) => writeln!(formatter, "{text}"),
        })
    }
}

impl fmt::Display for InvalidLine {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let expected = match self.text.split_whitespace().take(2).collect::<Vec<_>>()[..] {
            ["use", "network"] => "a line such as \"use network a4:91:b1:00:11:22 Home\"",
            ["use", ..] => "a line such as \"use mon-fri 09:00-17:00\"",
            ["limit", ..] => "a line such as \"limit 1 GB a day\"",
            ["slow", ..] => "a line such as \"slow * example.com to 1.1 Mbit/s\"",
            ["proxy", ..] => "a line such as \"proxy work * example.com\"",
            ["pause", ..] => "a line such as \"pause * example.com above 5 Mbit/s over 30 s for 1 h\"",
            _ => "\"allow|block <app> <destination>\"",
        };
        write!(formatter, "line {}: expected {expected}, found {:?}", self.number, self.text)
    }
}

impl Error for InvalidLine {}
