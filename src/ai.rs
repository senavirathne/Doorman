//! What an AI may change without an administrator's password. Doorman can't tell an AI from other programs. So these
//! changes only ever restrict apps that someone has chosen for this, and people can take them back.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::files::{read_if_there, replace};
use crate::rule::specificity;
use crate::site::domain_of;
use crate::{
    Action, App, AppPath, Command, Destination, Host, Invalid, Moment, Pause, ProfileName, Profiles, Rule, Rules,
    SpeedLimit, Step, StreamingSites, short_names,
};

const NEEDS_PASSWORD: &str = "This needs a password.";
/// In force at the same time.
const MOST_CHANGES: usize = 100;

/// Whether the name of a program says little about who runs a command.
pub(crate) fn is_shell(program: &str) -> bool {
    let name = program.strip_suffix(".exe").unwrap_or(program); // on Windows
    let on_mac = matches!(name, "sh" | "bash" | "zsh" | "fish" | "dash" | "login" | "env" | "xargs" | "timeout");
    on_mac || matches!(name, "cmd" | "conhost" | "powershell" | "pwsh")
}

/// The apps that programs may restrict, in a file with a path on each line. Only an administrator can change it.
pub struct AiApps {
    file: PathBuf,
}

/// A line of the rules that can only make an app connect less.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restriction {
    Block(Rule),
    Slow(SpeedLimit),
    Pause(Pause),
}

/// What a program has changed without an approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiChange {
    pub when: Moment,
    pub profile: ProfileName,
    pub line: Restriction,
    /// The scripts and programs behind it, the nearest first.
    pub by: String,
}

/// All of these changes, in a file next to the rules with the latest last. Only root can write it.
pub struct AiChanges {
    file: PathBuf,
    apps: AiApps,
    profiles: Profiles,
}

/// Which changes to take back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    /// Those of the latest command.
    Latest,
    All,
    Line(Restriction),
}

impl AiApps {
    /// The file is next to the rules, such as `/etc/doorman.ai-apps`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("ai-apps") }
    }

    pub fn list(&self) -> io::Result<Vec<AppPath>> {
        Ok(read_if_there(&self.file)?.lines().filter_map(|line| line.parse().ok()).collect())
    }

    /// Given the text of the file. Unlike `list`, this doesn't pass over mistakes.
    pub(crate) fn list_in(text: &str) -> Result<Vec<AppPath>, String> {
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        lines.map(|line| line.parse().map_err(|_| format!("“{line}” isn’t the full path of an app"))).collect()
    }

    pub fn add(&self, app: &AppPath) -> io::Result<()> {
        let mut apps = self.list()?;
        if !apps.contains(app) {
            apps.push(app.clone());
        }
        write(&self.file, &apps)
    }

    /// Says whether it was one of them.
    pub fn remove(&self, app: &AppPath) -> io::Result<bool> {
        let mut apps = self.list()?;
        let before = apps.len();
        apps.retain(|other| other != app);
        write(&self.file, &apps)?;
        Ok(apps.len() < before)
    }
}

impl AiChanges {
    /// The file is next to the rules, such as `/etc/doorman.ai-changes`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        let rules = rules.as_ref();
        Self { file: rules.with_extension("ai-changes"), apps: AiApps::new(rules), profiles: Profiles::new(rules) }
    }

    /// Those that are still in the rules, because someone can have changed these. An error if the rules have a mistake,
    /// because that says nothing about them.
    pub fn list(&self) -> io::Result<Vec<AiChange>> {
        let mut changes: Vec<AiChange> =
            read_if_there(&self.file)?.lines().filter_map(|line| line.parse().ok()).collect();
        let profiles: HashSet<ProfileName> = changes.iter().map(|change| change.profile.clone()).collect();
        for profile in profiles {
            let rules = match self.profiles.rules(&profile).and_then(|file| file.load()) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Rules::default(), // the profile is gone
                rules => rules?,
            };
            changes.retain(|change| change.profile != profile || change.line.is_in(&rules));
        }
        Ok(changes)
    }

    /// Forgets those that aren't in the rules any more. If a person sets the same later, it's theirs.
    pub(crate) fn forget_gone(&self) -> io::Result<()> {
        let changes = self.list()?;
        if changes.len() == read_if_there(&self.file)?.lines().count() { Ok(()) } else { write(&self.file, &changes) }
    }

    /// Does all of what a program asks for in the profile in use, or nothing. An error if that needs the password.
    pub fn make(&self, step: Step, by: &str, now: Moment) -> Result<Vec<AiChange>, String> {
        step.check(now)?;
        let error = |error: io::Error| error.to_string();
        let profile = self.profiles.current().map_err(error)?;
        let lines = restrictions(step, &profile).ok_or(NEEDS_PASSWORD)?;
        let apps = self.apps.list().map_err(error)?;
        let is_chosen = |app: &App| matches!(app, App::At(path) if apps.iter().any(|chosen| chosen.contains(path)));
        if let Some(line) = lines.iter().find(|line| !is_chosen(line.app())) {
            return Err(format!("{} isn’t an app that an AI may restrict.", line.app()));
        }
        let streaming = StreamingSites::new(self.profiles.file_in_use()).hosts().map_err(error)?;
        let mut changes = self.list().map_err(error)?;
        let is_here = |change: &AiChange| change.profile == profile;
        let before = changes.iter().filter(|change| is_here(change)).map(|change| change.line.clone());
        let own: Vec<Restriction> = before.chain(lines.iter().cloned()).collect();
        let add = |rules: &mut Rules| lines.iter().try_for_each(|line| line.add_to(rules, &own, &streaming));
        let file = self.profiles.rules(&profile).map_err(error)?;
        add(&mut file.load().map_err(error)?)?; // stops here before anything has changed
        changes.retain(|change| !is_here(change) || !lines.iter().any(|line| line.replaces(&change.line)));
        let new = lines.iter().cloned();
        let made: Vec<AiChange> =
            new.map(|line| AiChange { when: now, profile: profile.clone(), line, by: by.to_string() }).collect();
        changes.extend(made.iter().cloned());
        if changes.len() > MOST_CHANGES {
            return Err("An AI has changed too much already. Take some of it back first.".to_string());
        }
        write(&self.file, &changes).map_err(error)?;
        file.change(add).map_err(error)??;
        Ok(made)
    }

    /// Notes that a pause has blocked something, if a program has made the pause. Then both can be taken back.
    pub(crate) fn add_result_of(&self, pause: &Pause, block: &Rule) -> io::Result<()> {
        let mut changes = self.list()?;
        let is_pause = |change: &&AiChange| matches!(&change.line, Restriction::Pause(other) if other == pause);
        let Some(change) = changes.iter().find(is_pause).cloned() else { return Ok(()) };
        changes.push(AiChange { line: Restriction::Block(block.clone()), ..change });
        write(&self.file, &changes)
    }

    /// Says how many it has taken back.
    pub fn undo(&self, which: &Undo) -> io::Result<usize> {
        let changes = self.list()?;
        let latest = changes.last().map(|change| change.when);
        let (wanted, others): (Vec<AiChange>, Vec<AiChange>) = changes.into_iter().partition(|change| match which {
            Undo::Latest => Some(change.when) == latest,
            Undo::All => true,
            Undo::Line(line) => change.line == *line,
        });
        if wanted.is_empty() {
            return Ok(0);
        }
        for change in &wanted {
            self.profiles.rules(&change.profile)?.change(|rules| change.line.remove_from(rules))?;
        }
        write(&self.file, &others)?;
        Ok(wanted.len())
    }
}

/// None if someone asks for anything else than restrictions in this profile.
fn restrictions(Step { profile, command }: Step, in_use: &ProfileName) -> Option<Vec<Restriction>> {
    if profile.is_some_and(|profile| profile != *in_use) {
        return None;
    }
    match command {
        Command::Add(rule) if rule.action == Action::Block => {
            Some(vec![Restriction::Block(Rule { app: rule.app.real(), ..rule })])
        }
        Command::Slow(limits) => {
            let real = |limit: SpeedLimit| SpeedLimit { app: limit.app.real(), ..limit };
            Some(limits.into_iter().map(real).map(Restriction::Slow).collect())
        }
        Command::Pause(pauses) => {
            let real = |pause: Pause| Pause { app: pause.app.real(), ..pause };
            Some(pauses.into_iter().map(real).map(Restriction::Pause).collect())
        }
        Command::Do(steps) => {
            let steps: Option<Vec<_>> = steps.into_iter().map(|step| restrictions(step, in_use)).collect();
            Some(steps?.concat())
        }
        _ => None,
    }
}

impl Restriction {
    fn app(&self) -> &App {
        match self {
            Self::Block(rule) => &rule.app,
            Self::Slow(limit) => &limit.app,
            Self::Pause(pause) => &pause.app,
        }
    }

    fn destination(&self) -> &Destination {
        match self {
            Self::Block(rule) => &rule.destination,
            Self::Slow(limit) => &limit.destination,
            Self::Pause(pause) => &pause.destination,
        }
    }

    /// Whether adding this one removes the other one.
    fn replaces(&self, other: &Self) -> bool {
        let is_same_kind = match (self, other) {
            (Self::Block(new), Self::Block(old)) => new.until.is_none() || old.until.is_some(),
            (Self::Slow(_), Self::Slow(_)) | (Self::Pause(_), Self::Pause(_)) => true,
            _ => false,
        };
        is_same_kind && self.app() == other.app() && self.destination() == other.destination()
    }

    /// An error if that would replace what a person has decided, or make something faster. The program's own lines
    /// don't count. `streaming` has the hosts of the streaming sites, which can have a speed too.
    fn add_to(&self, rules: &mut Rules, own: &[Self], streaming: &[Host]) -> Result<(), String> {
        let is_other = |line: &Self| !own.contains(line);
        let of_streaming = rules.streaming_speed().into_iter().flat_map(|speed| {
            let to = |host: &Host| Destination { host: host.clone(), port: None };
            streaming.iter().map(move |host| SpeedLimit { app: App::Any, destination: to(host), speed })
        });
        let limits: Vec<SpeedLimit> = of_streaming.chain(rules.speed_limits().cloned()).collect();
        let present = rules.iter().map(|rule| Self::Block(rule.clone()));
        let present = present.chain(limits.iter().cloned().map(Self::Slow));
        let present = present.chain(rules.pauses().cloned().map(Self::Pause));
        let is_in_the_way = |line: Self| match (self, &line) {
            _ if !is_other(&line) || line == *self => false,
            (Self::Slow(new), Self::Slow(old)) => self.replaces(&line) || is_faster(new, old),
            _ => self.replaces(&line),
        };
        if present.into_iter().any(is_in_the_way) {
            return Err(NEEDS_PASSWORD.to_string());
        }
        match self.clone() {
            Self::Block(rule) => rules.add(rule),
            Self::Slow(limit) => rules.add_speed_limit(limit),
            Self::Pause(pause) => rules.add_pause(pause),
        }
        Ok(())
    }

    fn is_in(&self, rules: &Rules) -> bool {
        match self {
            Self::Block(own) => rules.iter().any(|rule| rule == own),
            Self::Slow(own) => rules.speed_limits().any(|limit| limit == own),
            Self::Pause(own) => rules.pauses().any(|pause| pause == own),
        }
    }

    fn remove_from(&self, rules: &mut Rules) {
        match self {
            _ if !self.is_in(rules) => false,
            Self::Block(rule) => rules.remove_rule(rule),
            Self::Slow(limit) => rules.remove_speed_limit(&limit.app, &limit.destination),
            Self::Pause(pause) => rules.remove_pause(&pause.app, &pause.destination),
        };
    }
}

/// Whether something that has the old limit could get faster with the new one.
fn is_faster(new: &SpeedLimit, old: &SpeedLimit) -> bool {
    let is_for_app = matches!(&new.app, App::At(path) if old.app.includes(path));
    let comes_first = specificity(&new.app, &new.destination) >= specificity(&old.app, &old.destination);
    is_for_app && comes_first && can_meet(&new.destination.host, &old.destination.host) && new.speed > old.speed
}

/// Whether a host can belong to both. Rather yes than no.
fn can_meet(one: &Host, other: &Host) -> bool {
    let domain = |host: &Host| match host {
        Host::Name(name) | Host::Domain(name) => Some(domain_of(name).to_string()),
        Host::Pattern(pattern) => {
            let (_, end) = pattern.as_str().rsplit_once('*')?;
            Some(domain_of(&end.split_once('.')?.1.parse().ok()?).to_string())
        }
        _ => None,
    };
    let is_part = |one: &str, other: &str| one == other || one.ends_with(&format!(".{other}"));
    match (domain(one), domain(other)) {
        (Some(one), Some(other)) => is_part(&one, &other) || is_part(&other, &one),
        _ => true,
    }
}

impl AiChange {
    /// For people, such as `WhatsApp is blocked at media*.whatsapp.net`.
    pub fn text(&self) -> String {
        let (name, to) = (self.line.app().name(), self.line.destination());
        let at = if *to == Destination::EVERYTHING { String::new() } else { format!(" at {to}") };
        match &self.line {
            Restriction::Block(rule) => {
                let until = rule.until.map_or(String::new(), |end| format!(" until {end}"));
                if *to == Destination::CALLS {
                    format!("Calls and games in {name} are blocked{until}")
                } else {
                    format!("{name} is blocked{at}{until}")
                }
            }
            Restriction::Slow(limit) => format!("{name} gets at most {}{at}", limit.speed),
            Restriction::Pause(pause) => {
                format!("{name} is blocked for {}{at} when it downloads faster than {}", pause.time, pause.speed)
            }
        }
    }

    pub(crate) fn app_name(&self) -> &str {
        self.line.app().name()
    }

    /// The first one behind it that isn't a shell, such as `claude`.
    pub fn program(&self) -> String {
        let names = short_names(&self.by);
        let program = names.split(", ").find(|name| !name.is_empty() && !is_shell(name));
        program.unwrap_or("A program").to_string()
    }
}

impl FromStr for Restriction {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text.split_once(' ') {
            Some(("slow", limit)) => limit.parse().map(Self::Slow),
            Some(("pause", pause)) => pause.parse().map(Self::Pause),
            _ => text.parse().and_then(|rule: Rule| match rule.action {
                Action::Block => Ok(Self::Block(rule)),
                Action::Allow => Err(Invalid),
            }),
        }
    }
}

impl fmt::Display for Restriction {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Block(rule) => rule.fmt(formatter),
            Self::Slow(limit) => write!(formatter, "slow {limit}"),
            Self::Pause(pause) => write!(formatter, "pause {pause}"),
        }
    }
}

impl FromStr for AiChange {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let parts: Vec<&str> = text.split('\t').collect();
        let [when, profile, line, by] = parts[..] else { return Err(Invalid) };
        Ok(Self { when: when.parse()?, profile: profile.parse()?, line: line.parse()?, by: by.to_string() })
    }
}

impl fmt::Display for AiChange {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { when, profile, line, by } = self;
        write!(formatter, "{when}\t{profile}\t{line}\t{}", by.replace(['\t', '\n'], " "))
    }
}

/// Changes the file in one step: a reader sees the old lines or the new ones.
fn write(file: &Path, lines: &[impl ToString]) -> io::Result<()> {
    replace(file, &lines.iter().map(|line| line.to_string() + "\n").collect::<String>())
}
