use std::error::Error;
use std::fmt;
use std::str::FromStr;

use crate::{Action, App, Connection, Destination, Host, Kind, Rule, Schedule};

/// The text of a rules file, with its comments. The order of the rules doesn't matter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules(Vec<Line>);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Rule(Rule),
    /// When Doorman uses these rules by itself.
    Use(Schedule),
    /// A comment or a blank line.
    Note(String),
}

/// A line that is neither a rule, a comment nor blank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidLine {
    number: usize,
    text: String,
}

impl Rules {
    /// What the most specific matching rule says, or None if no rule matches.
    pub fn decide(&self, connection: &Connection) -> Option<Action> {
        self.deciding_rule(connection).map(|rule| rule.action)
    }

    /// The most specific rule that matches.
    pub fn deciding_rule(&self, connection: &Connection) -> Option<&Rule> {
        let matching = self.iter().filter(|rule| rule.matches(connection));
        matching.max_by_key(|rule| (rule.specificity(), rule.action))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.0.iter().filter_map(|line| match line {
            Line::Rule(rule) => Some(rule),
            Line::Use(_) | Line::Note(_) => None,
        })
    }

    /// When Doorman uses these rules by itself.
    pub fn schedule(&self) -> Option<&Schedule> {
        self.0.iter().find_map(|line| if let Line::Use(schedule) = line { Some(schedule) } else { None })
    }

    pub fn set_schedule(&mut self, schedule: Option<Schedule>) {
        self.0.retain(|line| !matches!(line, Line::Use(_)));
        self.0.extend(schedule.map(Line::Use));
    }

    /// What the rule for exactly this app and destination says, if there is one.
    pub fn find(&self, app: &App, destination: &Destination) -> Option<Action> {
        let same = self.iter().filter(|rule| rule.app == *app && rule.destination == *destination);
        same.map(|rule| rule.action).max()
    }

    /// What the rule for every app and every destination makes of these rules.
    pub fn kind(&self) -> Kind {
        match self.find(&App::Any, &Destination { host: Host::Any, port: None }) {
            Some(Action::Allow) => Kind::BlockList,
            Some(Action::Block) => Kind::AllowList,
            None => Kind::Ask,
        }
    }

    /// Adds a rule, in place of any other for the same app and destination.
    pub fn add(&mut self, rule: Rule) {
        self.remove(&rule.app, &rule.destination);
        self.0.push(Line::Rule(rule));
    }

    /// Removes the rule for exactly this app and destination. Says whether there was one.
    pub fn remove(&mut self, app: &App, destination: &Destination) -> bool {
        let before = self.0.len();
        self.0.retain(|line| !matches!(line, Line::Rule(rule) if rule.app == *app && rule.destination == *destination));
        self.0.len() < before
    }
}

impl FromStr for Rules {
    type Err = InvalidLine;

    fn from_str(text: &str) -> Result<Self, InvalidLine> {
        let line = |(index, text): (usize, &str)| {
            if text.trim().is_empty() || text.trim_start().starts_with('#') {
                return Ok(Line::Note(text.to_string()));
            }
            let line = match text.trim().strip_prefix("use ") {
                Some(schedule) => schedule.parse().map(Line::Use),
                None => text.parse().map(Line::Rule),
            };
            line.map_err(|_| InvalidLine { number: index + 1, text: text.to_string() })
        };
        text.lines().enumerate().map(line).collect::<Result<_, _>>().map(Self)
    }
}

impl fmt::Display for Rules {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.iter().try_for_each(|line| match line {
            Line::Rule(rule) => writeln!(formatter, "{rule}"),
            Line::Use(schedule) => writeln!(formatter, "use {schedule}"),
            Line::Note(text) => writeln!(formatter, "{text}"),
        })
    }
}

impl fmt::Display for InvalidLine {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "line {}: {}, found {:?}", self.number, crate::Invalid, self.text)
    }
}

impl Error for InvalidLine {}
