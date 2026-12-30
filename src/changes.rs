//! Carries out what someone wants to change. The command does so as root, and the firewall once someone has approved it.

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::Path;

use crate::snapshot::is_saved_state;
use crate::{
    AiApps, AiChanges, App, Command, End, ListName, ListSource, ListsInUse, LogLimit, Moment, OwnList, OwnLists, Part,
    Pause, Preview, Profiles, Proxies, ProxyName, ProxyPlace, ProxyRule, Reset, Router, Rule, RulesFile, Schedule,
    Settings, Snapshot, Snapshots, SpeedLimit, Step, StreamingSites, StrictMode, command_line,
};

/// Everything is in files next to the rules, which the firewall reads again whenever they change.
pub struct Changes<'a> {
    /// Such as `/etc/doorman.rules`.
    pub rules: &'a Path,
    pub now: Moment,
    /// Of the network that this Mac is on.
    pub router: &'a dyn Fn() -> io::Result<Router>,
    /// Reads a file that a command names.
    pub file: &'a dyn Fn(&Path) -> io::Result<String>,
    /// How the menu and the window look for whoever asks. None for root, who has neither.
    pub settings: Option<Settings>,
}

impl Changes<'_> {
    /// Returns what there is to say about it, which is nothing for most changes. Links to programs stay as they are, so
    /// `Step::real` comes first.
    pub fn make(&self, step: Step) -> io::Result<String> {
        step.check(self.now).map_err(io::Error::other)?;
        let notes = step.notes();
        self.carry_out(step).map(|text| notes + &text)
    }

    fn carry_out(&self, Step { profile, command }: Step) -> io::Result<String> {
        let rules = self.rules;
        let profiles = Profiles::new(rules);
        let file = profile.map_or_else(|| Ok(RulesFile::new(rules)), |name| profiles.rules(&name))?;
        let (lists, own_lists) = (ListsInUse::new(rules), OwnLists::new(rules));
        let (streaming_sites, proxies) = (StreamingSites::new(rules), Proxies::new(rules));
        match command {
            Command::Add(rule) => file.change(|rules| rules.add(rule)),
            Command::Remove(app, destination) => {
                let is_removed = file.change(|rules| rules.remove(&app, &destination))?;
                expect(is_removed, || format!("there is no rule for {app} {destination}"))
            }
            Command::RemoveRule(rule) => {
                let is_removed = file.change(|rules| rules.remove_rule(&rule))?;
                expect(is_removed, || format!("there is no rule {rule}"))
            }
            Command::Slow(limits) => {
                file.change(|rules| limits.into_iter().for_each(|limit| rules.add_speed_limit(limit)))
            }
            Command::FullSpeed(app, destinations) => {
                let is_removed = file.change(|rules| {
                    destinations.iter().filter(|destination| rules.remove_speed_limit(&app, destination)).count() > 0
                })?;
                expect(is_removed, || format!("there is no such speed limit for {app}"))
            }
            Command::Pause(pauses) => file.change(|rules| pauses.into_iter().for_each(|pause| rules.add_pause(pause))),
            Command::Unpause(app, destinations) => {
                let is_removed = file.change(|rules| {
                    destinations.iter().filter(|destination| rules.remove_pause(&app, destination)).count() > 0
                })?;
                expect(is_removed, || format!("there is no such pause for {app}"))
            }
            Command::AddProxy(name, proxy) => match proxy.missing_secret() {
                Some(secret) => Err(io::Error::other(format!("the {secret} is missing"))),
                None => proxies.add(&name, proxy),
            },
            Command::RemoveProxy(name) => {
                for profile in profiles.list()? {
                    let rules = profiles.rules(&profile.name)?.load()?;
                    let Some(rule) = rules.proxy_rules().find(|rule| rule.proxy.as_ref() == Some(&name)) else {
                        continue;
                    };
                    let place = (rule.place != ProxyPlace::EVERYWHERE).then(|| rule.place.to_string());
                    let words =
                        ["doorman".to_string(), "proxy".to_string(), "forget".to_string(), rule.app.to_string()];
                    let command = command_line::join(words.into_iter().chain(place));
                    return Err(io::Error::other(format!(
                        "{} still uses it in the profile {}. First: {command}",
                        rule.app.name(),
                        profile.name
                    )));
                }
                expect(proxies.remove(&name)?, || format!("there is no proxy {name}"))
            }
            Command::UseProxy(new) => {
                let known = proxies.list()?;
                let is_known = |name: &ProxyName| known.iter().any(|(other, _)| other == name);
                if let Some(name) = new.iter().filter_map(|rule| rule.proxy.as_ref()).find(|name| !is_known(name)) {
                    return Err(io::Error::other(format!(
                        "there is no proxy {name}. Add it first, such as: doorman proxy add {name} socks5://127.0.0.1:1080"
                    )));
                }
                file.change(|rules| new.into_iter().for_each(|rule| rules.add_proxy_rule(rule)))
            }
            Command::ForgetProxy(app, places) => {
                let is_removed = file
                    .change(|rules| places.iter().filter(|place| rules.remove_proxy_rule(&app, place)).count() > 0)?;
                let places: String = places.iter().map(|place| format!(" {place}")).collect();
                expect(is_removed, || format!("no proxy is chosen for {app}{}", places.trim_end_matches(" *")))
            }
            Command::AddAiApp(app) => AiApps::new(rules).add(&app),
            Command::RemoveAiApp(app) => {
                expect(AiApps::new(rules).remove(&app)?, || format!("{app} isn't one of the apps for an AI"))
            }
            Command::Undo(which) => {
                let count = AiChanges::new(rules).undo(&which)?;
                expect(count > 0, || "there is nothing to take back".to_string())?;
                return Ok(format!("Taken back: {count} {}\n", if count == 1 { "change" } else { "changes" }));
            }
            Command::AddProfile(name, kind) => profiles.add(&name, kind),
            Command::UseProfile(name) => profiles.switch_to(&name),
            Command::Off => profiles.switch_off(),
            Command::On => profiles.switch_on(),
            Command::RemoveProfile(name) => profiles.remove(&name),
            Command::ChangeKind(name, kind) => profiles.rules(&name)?.change(|rules| rules.set_kind(kind)),
            Command::AddSchedule(choice, schedule) => {
                profiles.times_of(&choice)?.change(|times| times.add_schedule(schedule))
            }
            Command::RemoveSchedule(choice, which) => {
                let is_unwanted = |schedule: &Schedule| which.as_ref().is_none_or(|which| which == schedule);
                let is_removed = profiles.times_of(&choice)?.change(|times| times.remove_schedules(is_unwanted))?;
                expect(is_removed || which.is_none(), || format!("{choice} has no such time"))
            }
            Command::Limit(name, part, limit) => {
                let limit = limit.map(|limit| limit.starting(self.now));
                let was_there = profiles.rules(&name)?.change(|rules| rules.set_limit(&part, limit))?;
                expect(was_there || limit.is_some(), || {
                    let part = if part.is_everything() { String::new() } else { format!(" for {}", part.label()) };
                    format!("{name} has no limit{part}")
                })
            }
            Command::AddNetwork(name, network, router) => {
                let router = router.map_or_else(self.router, Ok)?;
                let network = format!("{router} {network}").parse().map_err(io::Error::other)?;
                let before = profiles.add_network(&name, network)?.filter(|before| *before != name);
                let moved = |before| format!("This network has moved from the profile {before} to {name}.\n");
                return Ok(before.map(moved).unwrap_or_default());
            }
            Command::RemoveNetwork(name, network) => {
                expect(profiles.remove_network(&name, &network)?, || format!("{name} has no network {network}"))
            }
            Command::SlowStreaming(speed) => file.change(|rules| rules.set_streaming_speed(speed)),
            Command::AddStreamingSite(site, host) => streaming_sites.add(&site, host.as_ref()),
            Command::RemoveStreamingSite(site, host) => {
                let from = host.as_ref().map_or(String::new(), |host| format!(" from {host}"));
                expect(streaming_sites.remove(&site, host.as_ref())?, || format!("{site}{from} isn't slowed down"))
            }
            Command::DeleteStreamingSite(site, host) => {
                expect(streaming_sites.delete(&site, &host)?, || format!("nobody has added {host} to {site}"))
            }
            Command::ResetStreamingSites => streaming_sites.reset(),
            Command::AddBlocklist(source) => {
                if let ListSource::Own(name) = &source {
                    own_lists.read(name)?;
                }
                lists.add(&source)
            }
            Command::RemoveBlocklist(source) => {
                expect(lists.remove(&source)?, || format!("the blocklist {source} isn't in use"))
            }
            Command::ImportBlocklist(name, file) => {
                let list = read_list(&(self.file)(&file)?, &file)?;
                let text = import_text(&name, &list);
                own_lists.save(&name, list)?;
                lists.add(&ListSource::Own(name))?;
                return Ok(text);
            }
            Command::RemoveFromBlocklist(name, entry) => {
                let mut list = own_lists.read(&name)?;
                let is_entry = |line: &&crate::blocklists::Line| line.text == entry;
                let numbers: Vec<usize> = list.lines().filter(is_entry).map(|line| line.number).collect();
                expect(!numbers.is_empty(), || format!("{entry} isn't on the list {name}"))?;
                numbers.into_iter().for_each(|number| list.remove_line(number));
                expect(list.lines().next().is_some(), || format!("it is the last entry, so delete the list {name}"))?;
                own_lists.save(&name, list)
            }
            Command::DeleteBlocklist(source) => {
                let has_file = if let ListSource::Own(name) = &source { own_lists.delete(name)? } else { false };
                expect(lists.forget(&source)? || has_file, || format!("there is no list {source}"))
            }
            Command::KeepLog(change) => LogLimit::change(rules, change),
            Command::Strict(is_on) => StrictMode::turn(rules, is_on),
            Command::Reset(what @ (Reset::Rules | Reset::Everything)) => {
                let saved = self.save(&self.present()?)?;
                what.for_mac(rules)?;
                return Ok(saved);
            }
            Command::Reset(what) => what.for_mac(rules),
            Command::Import(file) => {
                let (new, present) = (self.snapshot(&file)?, self.present()?);
                let Preview { notes, .. } = new.preview(&present, None).map_err(io::Error::other)?;
                let saved = self.save(&present)?;
                new.put(rules).map_err(|error| io::Error::new(error.kind(), format!("{error}\n{saved}")))?;
                return Ok(notes.iter().map(|note| format!("{note}\n")).collect::<String>() + &saved);
            }
            Command::Do(steps) => {
                let carry_out = |(index, step)| self.carry_out(step).map_err(|error| in_step(index + 1, &error));
                return steps.into_iter().enumerate().map(carry_out).collect();
            }
            _ => Err(io::Error::other("this changes nothing")),
        }?;
        Ok(String::new())
    }

    /// The state in a file that a command names.
    pub(crate) fn snapshot(&self, file: &Path) -> io::Result<Snapshot> {
        (self.file)(file)?.parse().map_err(io::Error::other)
    }

    pub(crate) fn present(&self) -> io::Result<Snapshot> {
        Snapshot::of(self.rules, self.settings, self.now)
    }

    /// Keeps a state before another one takes its place. Says how to go back.
    fn save(&self, state: &Snapshot) -> io::Result<String> {
        let file = Snapshots::of_mac(self.rules).add(state)?;
        Ok(how_to_go_back(&file))
    }
}

/// Given the file with the state from before.
pub fn how_to_go_back(file: &Path) -> String {
    let file = file.to_string_lossy();
    format!("What was there before is saved. To go back: doorman import {}\n", command_line::quote(&file))
}

impl Step {
    /// An error if nobody can want this, such as a rule that is over already, or one for a place that can't exist. It comes
    /// before anybody has to approve it. Files can have such lines from older versions, and removing them works.
    pub(crate) fn check(&self, now: Moment) -> Result<(), String> {
        match &self.command {
            Command::Add(Rule { destination, until, .. }) => {
                destination.check()?;
                if let Some(End::At(end)) = until { check_end(*end, now) } else { Ok(()) }
            }
            Command::Slow(limits) => limits.iter().try_for_each(|limit| limit.destination.check()),
            Command::Pause(pauses) => pauses.iter().try_for_each(|pause| pause.destination.check()),
            Command::AddStreamingSite(_, Some(host)) => host.check(),
            Command::UseProxy(rules) => rules.iter().try_for_each(|rule| match &rule.place {
                ProxyPlace::To(destination) => destination.check(),
                ProxyPlace::In(_) => Ok(()),
            }),
            Command::Limit(_, part, Some(limit)) => {
                part.site.check()?;
                limit.starting(now).until.map_or(Ok(()), |end| check_end(end, now))
            }
            Command::AddSchedule(_, Schedule::Once { from, to }) => from.day.check().and_then(|()| check_end(*to, now)),
            Command::Strict(_) if cfg!(not(windows)) => {
                Err("Strict mode is only for Windows. A Mac doesn’t need it.".to_string())
            }
            Command::Do(steps) => steps.iter().enumerate().try_for_each(|(index, step)| {
                step.check(now).map_err(|problem| format!("step {}: {problem}", index + 1))
            }),
            _ => Ok(()),
        }
    }

    /// What someone should know, although the change works. Each note is a line.
    pub(crate) fn notes(&self) -> String {
        let mut notes = BTreeSet::new();
        self.add_notes(&mut notes);
        notes.into_iter().collect()
    }

    fn add_notes(&self, notes: &mut BTreeSet<String>) {
        let app = match &self.command {
            Command::Add(rule) => Some(&rule.app),
            Command::Slow(limits) => limits.first().map(|limit| &limit.app),
            Command::Do(steps) => return steps.iter().for_each(|step| step.add_notes(notes)),
            _ => None,
        };
        if let Some(App::At(app)) = app
            && app.is_missing()
        {
            notes.insert(format!("There is no app at {app} yet, so check the path.\n"));
        }
    }

    /// Names programs instead of links to them. Whoever approves it sees the program then, and nobody can put another one
    /// behind the link afterwards.
    pub fn real(self) -> Self {
        let command = match self.command {
            Command::Add(rule) => Command::Add(Rule { app: rule.app.real(), ..rule }),
            Command::Remove(app, destination) => Command::Remove(app.real(), destination),
            Command::Slow(limits) => {
                let real = |limit: SpeedLimit| SpeedLimit { app: limit.app.real(), ..limit };
                Command::Slow(limits.into_iter().map(real).collect())
            }
            Command::FullSpeed(app, places) => Command::FullSpeed(app.real(), places),
            Command::Pause(pauses) => {
                let real = |pause: Pause| Pause { app: pause.app.real(), ..pause };
                Command::Pause(pauses.into_iter().map(real).collect())
            }
            Command::Unpause(app, places) => Command::Unpause(app.real(), places),
            Command::UseProxy(rules) => {
                let real = |rule: ProxyRule| ProxyRule { app: rule.app.real(), ..rule };
                Command::UseProxy(rules.into_iter().map(real).collect())
            }
            Command::ForgetProxy(app, places) => Command::ForgetProxy(app.real(), places),
            Command::Limit(profile, part, limit) => {
                // The data of its helpers counts for the whole app.
                let app = match part.app.real() {
                    App::At(app) => App::At(app.bundle()),
                    app => app,
                };
                Command::Limit(profile, Part { app, ..part }, limit)
            }
            Command::AddAiApp(app) => Command::AddAiApp(app.real()),
            Command::Do(steps) => Command::Do(steps.into_iter().map(Self::real).collect()),
            command => command,
        };
        Self { command, ..self }
    }
}

fn check_end(end: Moment, now: Moment) -> Result<(), String> {
    end.day.check()?;
    if end > now { Ok(()) } else { Err("That time is over already, so choose a later one.".to_string()) }
}

/// For whoever wants to import a saved state as a list.
pub(crate) const NOT_A_LIST: &str = "This is a saved state of Doorman, not a block list. Load it under Settings, or in a \
    terminal with “doorman import <file>”.";

/// Reads the text of a blocklist. An error if there is nothing in it to block.
pub fn read_list(text: &str, name: &Path) -> io::Result<OwnList> {
    if is_saved_state(text) {
        return Err(io::Error::other(NOT_A_LIST));
    }
    let list = OwnList::from(text);
    let has_lines = list.lines().next().is_some();
    if has_lines { Ok(list) } else { Err(io::Error::other(format!("{}: there is nothing to block", name.display()))) }
}

/// Says which lines are left out.
fn import_text(name: &ListName, list: &OwnList) -> String {
    let count = list.lines().count();
    let mistakes = list.mistakes.iter();
    let mistakes =
        mistakes.map(|(number, line, mistake)| format!("Line {number} can't be used: {line}\n  {mistake}\n"));
    format!("{name}: {count} {}\n{}", if count == 1 { "entry" } else { "entries" }, mistakes.collect::<String>())
}

/// An error if what someone wants to remove isn't there.
fn expect(is_there: bool, mistake: impl FnOnce() -> String) -> io::Result<()> {
    if is_there { Ok(()) } else { Err(io::Error::new(ErrorKind::NotFound, mistake())) }
}

fn in_step(number: usize, error: &io::Error) -> io::Error {
    let others = if number == 1 { "Nothing has changed." } else { "The steps before it are done." };
    io::Error::new(error.kind(), format!("step {number}: {error}\n{others}"))
}
