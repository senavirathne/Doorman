//! What macOS shows to whoever has to approve a change. The firewall writes it from what it has understood, so it can't
//! say something else than what happens then.

use std::io;
use std::time::Duration;

use form_urlencoded::Serializer;

use crate::ai::SHELLS;
use crate::firewall::random_code;
use crate::words::{BE_ADMINISTRATOR, OS, PC};
use crate::{
    Action, App, AppPath, Changes, Choice, Command, Destination, End, Host, Kind, LogLimit, LogSize, Moment,
    NotChanged, Part, Pause, ProfileName, Profiles, ProxyPlace, ProxyRule, Reset, Rule, Setting, Signer, SpeedLimit,
    Step, Theme, Warnings, read_list, short_names, size,
};

/// So much of the text macOS shows. It drops the rest without a word.
const LENGTH: usize = 512;
/// Nobody reads a longer list.
const CHANGES: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Continues “Doorman is trying to”, such as with `use the profile “Travel”`.
    pub text: String,
    /// The changes, if they are too long for the text. Then people get to read them before.
    pub list: Option<String>,
}

impl Question {
    /// The size of the log is unknown while the firewall is off. The programs that ask have a name in the question, unless
    /// that is Doorman's own app.
    pub fn new(step: &Step, changes: &Changes, log: Option<&LogSize>, by: &str) -> Result<Self, String> {
        step.check(changes.now)?;
        // Someone chooses a state as a whole, however much it changes.
        let (state, asked) = match &step.command {
            Command::Import(file) => {
                let new = changes.snapshot(file).map_err(|error| error.to_string())?;
                let present = changes.present().map_err(|error| error.to_string())?;
                let state = format!("load the state from {}, with", new.saved.with_date(changes.now));
                (Some(state), new.preview(&present, log)?.changes)
            }
            Command::Do(steps) => (None, sentences(steps, changes, log)?),
            _ => (None, sentences(std::slice::from_ref(step), changes, log)?),
        };
        if state.is_none() && asked.len() > CHANGES {
            return Err(format!(
                "That is too much for one question. Make fewer changes at once, or {BE_ADMINISTRATOR}."
            ));
        }
        let by = match by {
            "" => String::new(),
            by => format!("\n\nAsked by {}", printable(&programs(by))),
        };
        let count = if asked.len() == 1 { "change".to_string() } else { format!("{} changes", asked.len()) };
        let (start, all) = match (&state, &asked[..]) {
            (None, [change]) => (String::new(), change.clone()),
            (state, asked) => {
                let these = if asked.len() == 1 { "this" } else { "these" };
                (format!("{} {these} {count}:\n", state.as_deref().unwrap_or("make")), numbered(asked))
            }
        };
        let text = format!("{start}{all}{by}");
        if text.encode_utf16().count() <= LENGTH {
            return Ok(Self { text, list: None });
        }
        let list = format!("{}\n\n{all}", by.trim_start()).trim_start().to_string();
        let start = state.as_deref().unwrap_or("make");
        Ok(Self { text: format!("{start} the {count} that you have just read{by}"), list: Some(list) })
    }
}

/// What each of these commands does. Those that differ only in the place are one sentence.
pub(crate) fn sentences(steps: &[Step], changes: &Changes, log: Option<&LogSize>) -> Result<Vec<String>, String> {
    let mut all = Vec::<Change>::new();
    for step in steps {
        let new = Change::of(step, changes, log).map_err(|error| error.to_string())?;
        match all.last_mut().filter(|last| !new.places.is_empty() && last.is_alike(&new)) {
            Some(last) => last.places.extend(new.places),
            None => all.push(new),
        }
    }
    Ok(all.iter().map(|change| printable(&change.text())).collect())
}

/// Each on a line of its own.
pub fn numbered(sentences: &[String]) -> String {
    let line = |(index, sentence): (usize, &String)| format!("{}. {sentence}", index + 1);
    sentences.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
}

impl Question {
    /// Where macOS asks for the password of an administrator instead, and for the sign-in dialog of Windows. They show no list, so
    /// people need to have read that.
    pub fn for_password(&self, has_shown_list: bool) -> Result<String, String> {
        if self.list.is_some() && !has_shown_list {
            return Err("That is too much for one question. Make fewer changes at once.".to_string());
        }
        Ok(format!("Doorman is trying to {}.", self.text.replace("\n\n", ".\n\n")))
    }

    /// For the answer to an alert that lasts.
    pub(crate) fn about_rule(rule: &Rule, now: Moment) -> Self {
        let Rule { action, app, destination, until } = rule;
        let change = Change::of_rule(*action, app, destination, *until, now);
        Self { text: printable(&change.text()), list: None }
    }

    /// For an app that somebody else has signed now, or that macOS can't check.
    pub(crate) fn about_signer(app: &AppPath, signer: &Signer) -> Self {
        let app = name(&App::At(app.clone()));
        let text = if signer.is_verified() {
            format!("let {app} go on with its rules, although it is signed by {signer} now")
        } else if signer.is_conclusive() {
            format!("let {app} go on with its rules, although nobody can confirm any more who made it")
        } else {
            format!("let {app} go on with its rules until Doorman starts again, although {OS} can’t check it")
        };
        Self { text: printable(&text), list: None }
    }

    /// For someone who has dragged the app to the Trash.
    pub(crate) fn about_missing_app() -> Self {
        let text = "uninstall the rest of itself, because its app is no longer in the Applications folder";
        Self { text: text.to_string(), list: None }
    }
}

impl Question {
    /// A bit less than the two minutes that AIs often wait for a command, so that they hear what has happened. For many changes,
    /// people get time to read on top of that.
    pub fn time_to_answer(&self) -> Duration {
        Duration::from_secs(if self.list.is_some() { 410 } else { 110 })
    }

    /// On one line, for a program that shows it.
    pub fn encode(&self) -> String {
        let mut pairs = Serializer::new(String::new());
        pairs.append_pair("text", &self.text);
        if let Some(list) = &self.list {
            pairs.append_pair("list", list);
        }
        pairs.finish()
    }
}

/// A question on its way to the program that shows it, and the answer on its way back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub question: Question,
    /// Only a yes brings it back. Without it, a program that just ends could pass for one.
    code: String,
}

impl Ask {
    pub fn new(question: Question) -> Self {
        Self { question, code: random_code() }
    }

    /// On one line.
    pub fn encode(&self) -> String {
        format!("code={}&{}", self.code, self.question.encode())
    }

    pub fn decode(line: &str) -> Self {
        let mut ask = Self { question: Question { text: String::new(), list: None }, code: String::new() };
        for (key, value) in form_urlencoded::parse(line.as_bytes()).into_owned() {
            match key.as_str() {
                "code" => ask.code = value,
                "text" => ask.question.text = value,
                "list" => ask.question.list = Some(value),
                _ => {}
            }
        }
        ask
    }

    /// What the program writes: whether someone has approved it, or why macOS couldn't ask.
    pub fn reply(&self, answer: Result<bool, String>) -> String {
        match answer {
            Ok(true) => format!("yes {}", self.code),
            Ok(false) => "no".to_string(),
            Err(problem) => format!("problem {problem}"),
        }
    }

    /// What the firewall makes of that.
    pub fn outcome(&self, reply: &str) -> Result<(), NotChanged> {
        match reply.split_once(' ').unwrap_or((reply, "")) {
            ("yes", code) if code == self.code => Ok(()),
            ("no", "") => Err(NotChanged::Cancelled),
            ("problem", problem) => Err(NotChanged::Problem(format!("{OS} can’t ask for the approval: {problem}"))),
            _ => Err(NotChanged::Problem("Doorman couldn’t ask for the approval, so nothing has changed.".to_string())),
        }
    }
}

/// The names of those that led to the command, such as `claude, Terminal`. Shells are between others, and say little.
fn programs(by: &str) -> String {
    const SHOWN: usize = 3;
    let names = short_names(by);
    let others: Vec<&str> = names.split(", ").filter(|name| !SHELLS.contains(name)).take(SHOWN).collect();
    if others.is_empty() { names } else { others.join(", ") }
}

/// Invisible letters, and those that change the direction of a text, could make it look like another one.
fn printable(text: &str) -> String {
    let show = |letter: char| match letter {
        '"' | '\'' | '\\' => letter.to_string(),
        letter => letter.escape_debug().to_string(),
    };
    text.chars().map(show).collect()
}

/// Such as `block every app at a.com and b.com until 18:00`.
#[derive(Default)]
struct Change {
    before: String,
    /// Where it applies. Several changes that differ only in this are one.
    places: Vec<String>,
    after: String,
}

impl Change {
    fn is_alike(&self, other: &Self) -> bool {
        self.before == other.before && self.after == other.after
    }

    fn text(&self) -> String {
        let Self { before, places, after } = self;
        if places.is_empty() { format!("{before}{after}") } else { format!("{before}{}{after}", list_of(places)) }
    }

    fn plain(text: impl Into<String>) -> Self {
        Self { before: text.into(), ..Self::default() }
    }

    /// What an app may do at some places.
    fn at(start: &str, app: &App, places: &[&Destination], end: &str) -> Self {
        if places.contains(&&Destination::EVERYTHING) {
            return Self::plain(format!("{start} {} everywhere{end}", name(app)));
        }
        if places == [&Destination::CALLS] {
            return Self::plain(format!("{start} calls and games in {}{end}", name(app)));
        }
        let places = places.iter().map(|place| place.label()).collect();
        Self { before: format!("{start} {} at ", name(app)), places, after: end.to_string() }
    }

    fn at_proxy_places(start: &str, places: &[&ProxyPlace]) -> Self {
        if places.contains(&&ProxyPlace::EVERYWHERE) {
            return Self::plain(format!("{start} everywhere"));
        }
        let label = |place: &&ProxyPlace| match place {
            ProxyPlace::To(destination) => destination.label(),
            ProxyPlace::In(country) => country.name().to_string(),
        };
        Self { before: format!("{start} at "), places: places.iter().map(label).collect(), after: String::new() }
    }

    fn of_rule(action: Action, app: &App, destination: &Destination, until: Option<End>, now: Moment) -> Self {
        let end = until.map(|until| format!(" until {}", end(until, now))).unwrap_or_default();
        Self::at(&action.to_string(), app, &[destination], &end)
    }

    fn of(step: &Step, changes: &Changes, log: Option<&LogSize>) -> io::Result<Self> {
        let in_profile = step
            .profile
            .as_ref()
            .map(|name| format!(", in the profile {name}", name = quoted(name)))
            .unwrap_or_default();
        let mut change = match &step.command {
            Command::KeepLog(choice) => Self::plain(LogLimit::from(*choice).change_text(log, changes.now)),
            Command::Strict(true) => {
                Self::plain("turn strict mode on, so that nothing connects while it can’t check it")
            }
            Command::Strict(false) => {
                Self::plain("turn strict mode off, so that apps can connect while it can’t check them")
            }
            command => Self::of_command(command, changes)?,
        };
        change.after += &in_profile;
        Ok(change)
    }

    fn of_command(command: &Command, changes: &Changes) -> io::Result<Self> {
        let now = changes.now;
        let limited = |profile: &ProfileName, Part { app, site }: &Part| {
            let profile = format!("the profile {}", quoted(profile));
            match (app, site) {
                (App::Any, Host::Any) => profile,
                (App::Any, site) => format!("{} in {profile}", site.label()),
                (app, Host::Any) => format!("the app {} in {profile}", name(app)),
                (app, site) => format!("{} in {} in {profile}", site.label(), name(app)),
            }
        };
        Ok(match command {
            Command::Add(Rule { action, app, destination, until }) => {
                Self::of_rule(*action, app, destination, *until, now)
            }
            Command::Remove(app, destination) => Self::at("remove the rule for", app, &[destination], ""),
            Command::RemoveRule(rule) => Self::plain(format!("remove the rule {rule}", rule = quoted(rule))),
            Command::Slow(limits) => {
                let Some(SpeedLimit { app, speed, .. }) = limits.first() else {
                    return Ok(Self::plain("change nothing"));
                };
                let places: Vec<&Destination> = limits.iter().map(|limit| &limit.destination).collect();
                Self::at("slow down", app, &places, &format!(" to {speed}"))
            }
            Command::FullSpeed(app, places) => {
                Self::at("give", app, &places.iter().collect::<Vec<_>>(), " its full speed again")
            }
            Command::SlowStreaming(Some(speed)) => {
                Self::plain(format!("slow down the videos of all streaming sites to {speed}"))
            }
            Command::SlowStreaming(None) => {
                Self::plain("give the videos of all streaming sites their full speed again")
            }
            Command::Pause(pauses) => {
                let Some(Pause { app, speed, over, time, .. }) = pauses.first() else {
                    return Ok(Self::plain("change nothing"));
                };
                let app = if *app == App::Any { "any app".to_string() } else { name(app) };
                let amount = size(speed.bits_per_second() / 8 * over.seconds());
                let places: Vec<String> = pauses.iter().map(|pause| pause.destination.label()).collect();
                let (site, from) = if pauses.iter().any(|pause| pause.destination == Destination::EVERYTHING) {
                    ("a site".to_string(), "there".to_string())
                } else {
                    (list_of(&places), "there".to_string())
                };
                Self::plain(format!(
                    "block {site} for {time} whenever {app} downloads more than {amount} in {over} s from {from}"
                ))
            }
            Command::Unpause(app, places) => {
                Self::at("no longer stop large downloads of", app, &places.iter().collect::<Vec<_>>(), "")
            }
            Command::AddProxy(name, proxy) => {
                Self::plain(format!("add the proxy {name}, {proxy}", name = quoted(name)))
            }
            Command::RemoveProxy(name) => Self::plain(format!("remove the proxy {name}", name = quoted(name))),
            Command::UseProxy(rules) => {
                let Some(ProxyRule { proxy, app, .. }) = rules.first() else {
                    return Ok(Self::plain("change nothing"));
                };
                let places: Vec<&ProxyPlace> = rules.iter().map(|rule| &rule.place).collect();
                match proxy {
                    Some(proxy) => {
                        let through = format!("send {} through the proxy {}", name(app), quoted(proxy));
                        Self::at_proxy_places(&through, &places)
                    }
                    None => Self::at_proxy_places(&format!("let {} connect without a proxy", name(app)), &places),
                }
            }
            Command::ForgetProxy(app, places) => {
                let places: Vec<&ProxyPlace> = places.iter().collect();
                Self::at_proxy_places(&format!("forget which proxy is for {}", name(app)), &places)
            }
            Command::AddProfile(name, kind) => Self::plain(format!(
                "add the profile {name}, {}",
                match kind {
                    Kind::BlockList => "in which every app can connect, except for those that you block",
                    Kind::AllowList => "in which only the apps that you allow can connect",
                    Kind::Ask => "which asks about each app",
                },
                name = quoted(name)
            )),
            Command::RemoveProfile(name) => {
                Self::plain(format!("remove the profile {name} with its rules", name = quoted(name)))
            }
            Command::UseProfile(name) => Self::plain(format!("use the profile {name}", name = quoted(name))),
            Command::ChangeKind(name, kind) => Self::plain(match kind {
                Kind::BlockList => {
                    format!("let every app without a rule connect in the profile {name}", name = quoted(name))
                }
                Kind::AllowList => format!("block every app without a rule in the profile {name}", name = quoted(name)),
                Kind::Ask => format!("ask about each app without a rule in the profile {name}", name = quoted(name)),
            }),
            Command::Off => Self::plain("turn itself off, so that every app can connect"),
            Command::On => Self::plain("turn itself on again"),
            Command::Quit => Self::plain("quit, so that every app can connect"),
            Command::Uninstall { everything: false } => {
                Self::plain("uninstall itself, and keep your rules for the next time")
            }
            Command::Uninstall { everything: true } => {
                Self::plain("uninstall itself, with all your rules, profiles and lists")
            }
            Command::Undo(_) => Self::plain("take back what an AI has changed"),
            Command::Start => Self::plain("start its firewall"),
            Command::Limit(profile, part, Some(limit)) => {
                Self::plain(format!("limit {} to {limit}", limited(profile, part)))
            }
            Command::Limit(profile, part, None) => {
                Self::plain(format!("remove the limit of {}", limited(profile, part)))
            }
            Command::AddSchedule(Choice::Profile(name), times) => {
                let times = times.label(now);
                Self::plain(format!("use the profile {name} by itself, {times}", name = quoted(name)))
            }
            Command::AddSchedule(Choice::Off, times) => {
                let times = times.label(now);
                Self::plain(format!("turn itself off, so that every app can connect, {times}"))
            }
            Command::RemoveSchedule(Choice::Profile(name), Some(times)) => {
                let times = times.label(now);
                Self::plain(format!("no longer use the profile {name} by itself, {times}", name = quoted(name)))
            }
            Command::RemoveSchedule(Choice::Profile(name), None) => {
                Self::plain(format!("no longer use the profile {name} at set times", name = quoted(name)))
            }
            Command::RemoveSchedule(Choice::Off, Some(times)) => {
                Self::plain(format!("no longer turn itself off, {}", times.label(now)))
            }
            Command::RemoveSchedule(Choice::Off, None) => Self::plain("no longer turn itself off at set times"),
            Command::AddNetwork(name, network, router) => {
                let network = match router {
                    Some(router) => {
                        format!("the network {network} with the router {router}", network = quoted(network))
                    }
                    None => format!("this network, {network}", network = quoted(network)),
                };
                let router = router.map_or_else(changes.router, Ok)?;
                let before = Profiles::new(changes.rules).of_network(router)?.filter(|before| before != name);
                let end = before.map(|before| format!(", and no longer the profile {}", quoted(&before)));
                let end = end.unwrap_or_default();
                Self::plain(format!("use the profile {name} by itself on {network}{end}", name = quoted(name)))
            }
            Command::RemoveNetwork(name, network) => Self::plain(format!(
                "no longer use the profile {name} by itself on the network {network}",
                name = quoted(name),
                network = quoted(network)
            )),
            Command::AddStreamingSite(site, Some(host)) => {
                Self::plain(format!("slow down the videos of {site} from {host} too", site = quoted(site)))
            }
            Command::AddStreamingSite(site, None) => {
                Self::plain(format!("slow down the videos of {site} too", site = quoted(site)))
            }
            Command::RemoveStreamingSite(site, Some(host)) => {
                Self::plain(format!("no longer slow down the videos of {site} from {host}", site = quoted(site)))
            }
            Command::RemoveStreamingSite(site, None) => {
                Self::plain(format!("no longer slow down the videos of {site}", site = quoted(site)))
            }
            Command::DeleteStreamingSite(site, host) => {
                Self::plain(format!("delete the address {host} of {site}", site = quoted(site)))
            }
            Command::ResetStreamingSites => Self::plain("go back to its own list of streaming sites"),
            Command::Reset(Reset::Rules) => {
                Self::plain("delete all your rules, profiles, lists and proxies, so that every app can connect")
            }
            Command::Reset(Reset::History) => {
                Self::plain("delete the log of connections and the data use, so that data limits start again")
            }
            Command::Reset(Reset::Everything) => Self::plain(
                "delete your rules, profiles, lists and proxies, its log and the data use, as if it were new",
            ),
            Command::AddBlocklist(source) => {
                Self::plain(format!("block what is on the list {source}", source = quoted(source)))
            }
            Command::RemoveBlocklist(source) => {
                Self::plain(format!("no longer block what is on the list {source}", source = quoted(source)))
            }
            Command::ImportBlocklist(name, file) => {
                let list = read_list(&(changes.file)(file)?, file)?;
                let first: Vec<String> = list.lines().take(3).map(|line| line.text.clone()).collect();
                let count = list.lines().count();
                let entries = if count == 1 { "entry".to_string() } else { format!("{count} entries") };
                let examples = if count > first.len() { ", such as " } else { ": " };
                Self::plain(format!(
                    "block the {entries} of the list {name}{examples}{}",
                    list_of(&first),
                    name = quoted(name)
                ))
            }
            Command::RemoveFromBlocklist(name, entry) => Self::plain(format!(
                "no longer block {entry} because of the list {name}",
                entry = quoted(entry),
                name = quoted(name)
            )),
            Command::DeleteBlocklist(source) => Self::plain(format!(
                "delete the list {source}, so that it blocks nothing any more",
                source = quoted(source)
            )),
            Command::AddAiApp(app) => Self::plain(format!(
                "let every program, and so an AI, block or slow down {} without asking you",
                name(&App::At(app.clone()))
            )),
            Command::RemoveAiApp(app) => Self::plain(format!(
                "no longer let programs block or slow down {} without asking you",
                name(&App::At(app.clone()))
            )),
            Command::Set(setting) => Self::plain(match setting {
                Setting::Speeds(unit) => format!("show speeds in {unit}"),
                Setting::MenuData(data) => format!("show the data of {} in its menu", data.when()),
                Setting::Mode(mode) => format!("use the {mode} mode"),
                Setting::Pin(true) => "keep its menu open".to_string(),
                Setting::Pin(false) => "let its menu close again".to_string(),
                Setting::Theme(Theme::System) => format!("use the theme of the {PC}"),
                Setting::Theme(theme) => format!("use the {theme} theme"),
                Setting::Warnings(Warnings::Off) => "no longer warn you".to_string(),
                Setting::Warnings(Warnings::List) => "show warnings only in its window".to_string(),
                Setting::Warnings(Warnings::Notify) => "show a notification for a serious warning".to_string(),
            }),
            _ => return Err(io::Error::other("This changes nothing.")),
        })
    }
}

/// With its path, unless that is the usual one.
fn name(app: &App) -> String {
    match app {
        App::Any => "every app".to_string(),
        App::Pattern(pattern) => format!("the apps at {}", pattern.as_str()),
        App::At(path) => {
            let name = path.name();
            let has_odd_spaces = name.trim() != name || name.contains("  "); // it would look like another app
            let is_usual = |folder: &str| !has_odd_spaces && path.as_str() == format!("{folder}/{name}.app");
            if ["/Applications", "/System/Applications"].into_iter().any(is_usual) {
                name.to_string()
            } else {
                format!("{name} ({path})")
            }
        }
    }
}

fn end(until: End, now: Moment) -> String {
    match until {
        End::At(moment) => moment.brief(now),
        End::Quit => "it quits".to_string(),
        End::Restart => format!("the {PC} restarts"),
    }
}

/// A name that someone has chosen. Quotes in it don't look like its end.
fn quoted(name: &impl ToString) -> String {
    format!("“{}”", name.to_string().replace(['“', '”'], "'"))
}

/// Such as `a.com, b.com and c.com`.
pub(crate) fn list_of(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [item] => item.clone(),
        [items @ .., last] => format!("{} and {last}", items.join(", ")),
    }
}
