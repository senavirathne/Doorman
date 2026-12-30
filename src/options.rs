//! The command line: `doorman [--rules <file>] [--profile <name>] <command>`.

use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::LazyLock;

use crate::automatic::are_ambiguous;
use crate::networks::network_name;
use crate::streaming::{hosts_of, without_scheme};
use crate::system::rules_path;
use crate::words::{PC, for_this_system};
use crate::{
    Action, App, AppPath, Choice, Days, Destination, End, Filter, GroupBy, Host, KeepLog, Kind, ListName, ListSource,
    Moment, NewLimit, Part, Pause, ProfileName, Prompt, Proxy, ProxyName, ProxyPlace, ProxyRule, Reset, Router, Rule,
    Schedule, Setting, Site, SiteName, Speed, SpeedLimit, Undo, Way, command_line, settings, typed_address, typed_site,
};

/// Explains every command, to people and to AIs.
pub static HELP: LazyLock<String> = LazyLock::new(|| for_this_system(include_str!("help.txt")).into_owned());
/// For people, with an example for what they need most.
pub static SHORT_HELP: LazyLock<String> =
    LazyLock::new(|| for_this_system(include_str!("help-short.txt")).into_owned());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub rules: PathBuf,
    pub step: Step,
    /// How Doorman has understood what isn't clear, to say so once it has worked.
    pub notes: Vec<String>,
}

/// A command, and whose rules it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// None for the profile in use.
    pub profile: Option<ProfileName>,
    pub command: Command,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// The commands that people need most.
    Help,
    AllHelp,
    Run,
    Status,
    Rules,
    /// How often each rule was used.
    RuleUses,
    Add(Rule),
    Remove(App, Destination),
    /// Only this one, as `Rules` shows it.
    RemoveRule(Rule),
    Slow(Vec<SpeedLimit>),
    /// Remove the speed limits.
    FullSpeed(App, Vec<Destination>),
    Pause(Vec<Pause>),
    /// Remove the pauses.
    Unpause(App, Vec<Destination>),
    Proxies,
    AddProxy(ProxyName, Proxy),
    RemoveProxy(ProxyName),
    /// Say whether it works.
    TestProxy(ProxyName),
    /// Which connections go through a proxy, or directly as an exception.
    UseProxy(Vec<ProxyRule>),
    /// Remove these lines.
    ForgetProxy(App, Vec<ProxyPlace>),
    Profiles,
    AddProfile(ProfileName, Kind),
    UseProfile(ProfileName),
    /// Use no profile, so that Doorman does nothing.
    Off,
    /// Go back to the profile from before.
    On,
    /// Stop the firewall, and close the door in the menu bar.
    Quit,
    /// Remove Doorman from this Mac. The rules, profiles and lists stay for the next time, unless everything should go.
    Uninstall {
        everything: bool,
    },
    /// Start the firewall again.
    Start,
    /// Go back to how it was on the first day.
    Reset(Reset),
    /// Save the rules, profiles, lists and settings to a file.
    Export(PathBuf),
    /// Load them again, in place of those that are there.
    Import(PathBuf),
    RemoveProfile(ProfileName),
    ChangeKind(ProfileName, Kind),
    /// Show when Doorman uses a profile or is off by itself.
    Schedules,
    /// Have Doorman use a profile, or be off, at these times too.
    AddSchedule(Choice, Schedule),
    /// No longer at these times, or at none.
    RemoveSchedule(Choice, Option<Schedule>),
    /// For all data, or for that of one app or site.
    Limit(ProfileName, Part, Option<NewLimit>),
    /// Use the profile on the network with this name and router. Without a router, that is the network that this
    /// Mac is on.
    AddNetwork(ProfileName, String, Option<Router>),
    RemoveNetwork(ProfileName, String),
    /// Lets the videos of all streaming sites have this speed, or any.
    SlowStreaming(Option<Speed>),
    StreamingSites,
    /// Without an address, switch all of the site's on again.
    AddStreamingSite(SiteName, Option<Host>),
    /// Without an address, switch all of the site's off.
    RemoveStreamingSite(SiteName, Option<Host>),
    /// Delete an address that someone has added.
    DeleteStreamingSite(SiteName, Host),
    ResetStreamingSites,
    Blocklists,
    /// Use a public list, or one that was imported before.
    AddBlocklist(ListSource),
    RemoveBlocklist(ListSource),
    /// Look for new versions now.
    UpdateBlocklists,
    BlocklistFormat,
    /// Show what the list in this file would have blocked.
    CheckBlocklist(PathBuf),
    /// Add the list in this file, or replace the one with this name.
    ImportBlocklist(ListName, PathBuf),
    ShowBlocklist(ListName),
    /// Remove one entry, as `ShowBlocklist` shows it.
    RemoveFromBlocklist(ListName, String),
    /// Delete an imported list, or forget the address of a public one.
    DeleteBlocklist(ListSource),
    Data,
    DataOfHosts,
    /// On each of so many days, today included.
    DataOfDays(u16),
    /// Count the data of the session from zero.
    NewSession,
    /// Show whom all apps have contacted, or only this one.
    Privacy(Option<AppPath>),
    /// Show what is worth a look.
    Warnings,
    /// No longer show the warnings about an app, or only about its connections to a host.
    Dismiss(AppPath, Option<Destination>),
    /// Say why the app was blocked there.
    Explain(AppPath, Destination),
    /// Show the ready questions for an AI.
    Prompts,
    /// Show one of them, on request with what the AI would read.
    Prompt {
        prompt: Prompt,
        with_data: bool,
    },
    /// Show how much of the log of connections stays.
    /// Show the apps that an AI may restrict without an approval.
    AiApps,
    AddAiApp(AppPath),
    RemoveAiApp(AppPath),
    /// Show what programs have changed without an approval.
    AiChanges,
    Undo(Undo),
    LogLimit,
    KeepLog(KeepLog),
    /// Whether nothing may connect while Doorman can't check it.
    Strict(bool),
    /// What Doorman says about itself.
    About,
    /// Show a report of a problem, with the latest connections of an app, or open it where someone can send it.
    Report {
        what: String,
        app: Option<AppPath>,
        to: Option<Way>,
    },
    /// Only its number.
    Version,
    /// How the menu and the window look.
    Settings,
    Set(Setting),
    Log(LogRequest),
    /// One after the other.
    Do(Vec<Step>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRequest {
    pub days: Days,
    pub filter: Filter,
    pub form: LogForm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogForm {
    #[default]
    Table,
    /// The table, with a question.
    ForAi,
    /// A table of the countries.
    ByCountry,
    /// A table of the apps, sites or countries, with the sums.
    Groups(GroupBy),
}

/// Says what is wrong with the arguments, so that whoever wrote them can correct them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrongArguments(String);

type Result<T> = std::result::Result<T, WrongArguments>;

/// What each argument should have been.
const APP: &str = "an app. Write its full path, such as /Applications/Slack.app, or \"*\" for every app";
const DESTINATION: &str = "a destination such as example.com, \"*.example.com\", 203.0.113.7, example.com:443 or calls";
const TIME: &str = "a time such as 18:00 or 2026-12-24 18:00, quit or restart";
const SPEED: &str = "a speed such as 1.1 Mbit/s";
const PROXY: &str = "a name for a proxy, such as work";
const PROXY_PLACE: &str =
    "a site such as example.com, an address such as 203.0.113.7, or a country such as country:Germany";
const PAUSE_TIME: &str = "a time such as 30 min or 2 h";
const PROFILE: &str = "a name for a profile";
const WAY: &str = "a way to send it: github or mail";
const KIND: &str = "a kind of profile: allow-list, block-list or ask";
const SCHEDULE: &str = "a time such as mon-fri 09:00-17:00, or 2026-12-24 18:00 to 2026-12-27 08:00";
const LIMIT: &str = "a limit such as 1 GB for 24 h or 500 MB a day";
const APP_OR_SITE: &str = "a site such as youtube.com, or the full path of an app such as /Applications/Slack.app";
const ROUTER: &str = "the hardware address of a router such as a4:91:b1:00:11:22";
const SITE: &str = "the name of a streaming site";
const APP_PATH: &str = "the path of an app such as /Applications/WhatsApp.app";
const CHANGE: &str = "a line that doorman ai-changes shows";
const LIST: &str = "the purpose, the https address or the name of a list";
const LIST_NAME: &str = "a name for a list";
const DAYS: &str = "a number of days";
const DAYS_OR_FILTER: &str = "a number of days, a day such as 2026-12-24, or a filter such as --by-domain";
const COLUMN: &str = "a column: program, site, country, times, duration, data, speed or last";
const GROUP: &str = "a kind of group: app, site, host, country, date or decision";
const KEEP_LOG: &str = "a time such as 60 days, a size such as 2 GB, or the word forever";
const SPEED_OVER: &str = "a number of seconds from 1 to 600";
const COUNTRY: &str = "a country’s two letters such as LK";

impl Options {
    pub fn parse<I, S>(arguments: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut words: Vec<String> = arguments.into_iter().map(|argument| argument.as_ref().to_string()).collect();
        let rules = take(&mut words, "--rules")?.map_or_else(rules_path, PathBuf::from);
        let mut notes = Vec::new();
        Ok(Self { rules, step: Step::parse(words, &mut notes)?, notes })
    }
}

impl Step {
    fn parse(mut words: Vec<String>, notes: &mut Vec<String>) -> Result<Self> {
        let profile = take(&mut words, "--profile")?.map(|name| read(&name, PROFILE)).transpose()?;
        let command = Command::parse(&words, notes)?;
        if profile.is_some() && !command.is_about_rules() {
            return Err(WrongArguments("--profile is only for the commands that show or change rules.".to_string()));
        }
        Ok(Self { profile, command })
    }

    /// One of several, as someone would type it in Terminal.
    fn parse_text(text: &str, notes: &mut Vec<String>) -> Result<Self> {
        let wrong = |mistake: &str| WrongArguments(format!("{text}: {mistake}"));
        let mut words = command_line::split(text).map_err(|_| wrong("A quote has no end."))?;
        let start = words.iter().take_while(|word| ["sudo", "doorman"].contains(&word.as_str())).count();
        match Self::parse(words.split_off(start), notes) {
            Ok(Self { command, .. }) if command.is_for_itself() => Err(wrong("This only works on its own.")),
            Ok(step) => Ok(step),
            Err(WrongArguments(mistake)) => Err(wrong(&mistake)),
        }
    }
}

impl Command {
    fn parse(words: &[String], notes: &mut Vec<String>) -> Result<Self> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        Ok(match words[..] {
            [] | ["help" | "--help" | "-h"] => Self::Help,
            ["help", "all"] => Self::AllHelp,
            ["run"] => Self::Run,
            ["status"] => Self::Status,
            ["about"] => Self::About,
            ["report", what, ref rest @ ..] if !what.trim().is_empty() => {
                let (app, to) = match *rest {
                    [] => (None, None),
                    ["for", app] => (Some(app), None),
                    ["to", way] => (None, Some(way)),
                    ["for", app, "to", way] | ["to", way, "for", app] => (Some(app), Some(way)),
                    _ => return Err(usage(&words)),
                };
                let app = app.map(|app| read(app, APP_PATH)).transpose()?;
                Self::Report { what: what.to_string(), app, to: to.map(|way| read(way, WAY)).transpose()? }
            }
            ["version" | "--version" | "-V"] => Self::Version,
            ["log", ref words @ ..] => Self::Log(LogRequest::parse(words)?),
            ["data"] => Self::Data,
            ["data", "hosts"] => Self::DataOfHosts,
            ["data", days] => Self::DataOfDays(read(days, DAYS)?),
            ["rules"] => Self::Rules,
            ["rules", "--uses"] => Self::RuleUses,
            ["remove", ref rule @ ..] if matches!(rule, ["allow" | "block", ..]) => {
                Self::RemoveRule(parse_rule(rule, notes)?.ok_or_else(|| usage(&words))?)
            }
            ["remove", app] => Self::Remove(read(app, APP)?, EVERYTHING),
            ["remove", app, destination] => Self::Remove(read(app, APP)?, read_destination(destination, notes)?),
            ["allow" | "block", ..] => Self::Add(parse_rule(&words, notes)?.ok_or_else(|| usage(&words))?),
            ["slow", "streaming", "never"] => Self::SlowStreaming(None),
            ["slow", "streaming", "to", ref speed @ ..] => Self::SlowStreaming(Some(read(&speed.join(" "), SPEED)?)),
            ["slow", app, "never"] => Self::FullSpeed(read(app, APP)?, vec![Destination::EVERYTHING]),
            ["slow", app, "to", ref speed @ ..] => {
                let (app, speed) = (read(app, APP)?, read(&speed.join(" "), SPEED)?);
                Self::Slow(vec![SpeedLimit { app, destination: Destination::EVERYTHING, speed }])
            }
            ["slow", app, ref places @ .., "never"] => Self::FullSpeed(read(app, APP)?, read_places(places, notes)?),
            ["slow", app, ref rest @ ..] => {
                let (places, speed) = split_at(rest, "to").ok_or_else(|| usage(&words))?;
                let (app, speed) = (read::<App>(app, APP)?, read(&speed.join(" "), SPEED)?);
                let limit = |destination| SpeedLimit { app: app.clone(), destination, speed };
                Self::Slow(read_places_to_slow(places, notes)?.into_iter().map(limit).collect())
            }
            ["proxies"] => Self::Proxies,
            ["proxy", "add", name, address] => {
                // The address can have a password in it, so this doesn't repeat it.
                let proxy = address
                    .parse()
                    .map_err(|problem| WrongArguments(format!("That isn’t the address of a proxy. {problem}")));
                Self::AddProxy(read(name, PROXY)?, proxy?)
            }
            ["proxy", "remove", name] => Self::RemoveProxy(read(name, PROXY)?),
            ["proxy", "test", name] => Self::TestProxy(read(name, PROXY)?),
            ["proxy", "use", proxy, app, ref places @ ..] => {
                let proxy = (proxy != ProxyName::NONE).then(|| read::<ProxyName>(proxy, PROXY)).transpose()?;
                let app: App = read(app, APP)?;
                let rule = |place| ProxyRule { proxy: proxy.clone(), app: app.clone(), place };
                Self::UseProxy(read_proxy_places(places)?.into_iter().map(rule).collect())
            }
            ["proxy", "forget", app, ref places @ ..] => Self::ForgetProxy(read(app, APP)?, read_proxy_places(places)?),
            ["pause", app, ref places @ .., "never"] if !places.is_empty() => {
                Self::Unpause(read(app, APP)?, read_places(places, notes)?)
            }
            ["pause", app, ref rest @ ..] => {
                let (places, rest) = split_at(rest, "above").ok_or_else(|| usage(&words))?;
                let (speed, time) = split_at(rest, "for").ok_or_else(|| usage(&words))?;
                let (speed, over) = split_at(speed, "over").unwrap_or((speed, &["5"]));
                let over = read(over.join(" ").trim_end_matches(" s"), SPEED_OVER)?;
                let (app, speed) = (read::<App>(app, APP)?, read(&speed.join(" "), SPEED)?);
                let time = read(&time.join(" "), PAUSE_TIME)?;
                let pause = |destination| Pause { app: app.clone(), destination, speed, over, time };
                Self::Pause(read_places(places, notes)?.into_iter().map(pause).collect())
            }
            ["profiles"] => Self::Profiles,
            ["profile", name] => Self::UseProfile(read(name, PROFILE)?),
            ["off"] => Self::Off,
            ["on"] => Self::On,
            ["quit"] => Self::Quit,
            ["uninstall"] => Self::Uninstall { everything: false },
            ["uninstall", "everything"] => Self::Uninstall { everything: true },
            ["start"] => Self::Start,
            ["reset", what] => Self::Reset(settings::read(what, &Reset::ALL).map_err(WrongArguments)?),
            ["export", file] => Self::Export(file.into()),
            ["import", file] => Self::Import(file.into()),
            ["add-profile", name, kind] => Self::AddProfile(read(name, PROFILE)?, read(kind, KIND)?),
            ["remove-profile", name] => Self::RemoveProfile(read(name, PROFILE)?),
            ["kind", name, kind] => Self::ChangeKind(read(name, PROFILE)?, read(kind, KIND)?),
            ["limit", name, ref part @ .., "none"] => Self::Limit(read(name, PROFILE)?, read_part(part)?, None),
            ["limit", name, ref words @ ..] if !words.is_empty() => {
                let amount = words.iter().position(|word| word.parse::<f64>().is_ok()).unwrap_or_default();
                let (part, limit) = words.split_at(amount);
                Self::Limit(read(name, PROFILE)?, read_part(part)?, Some(read(&limit.join(" "), LIMIT)?))
            }
            ["schedule"] => Self::Schedules,
            ["schedule", name, "never"] => Self::RemoveSchedule(read(name, PROFILE)?, None),
            ["schedule", name, ref times @ ..] if !times.is_empty() => {
                Self::AddSchedule(read(name, PROFILE)?, read_times(&times.join(" "))?)
            }
            ["unschedule", name, ref times @ ..] if !times.is_empty() => {
                Self::RemoveSchedule(read(name, PROFILE)?, Some(read(&times.join(" "), SCHEDULE)?))
            }
            ["add-network", name, network] => Self::AddNetwork(read(name, PROFILE)?, read_network(network)?, None),
            ["add-network", name, network, router] => {
                Self::AddNetwork(read(name, PROFILE)?, read_network(network)?, Some(read(router, ROUTER)?))
            }
            ["remove-network", name, network] => Self::RemoveNetwork(read(name, PROFILE)?, network.to_string()),
            ["streaming-sites"] => Self::StreamingSites,
            ["add-streaming-site", site] => Self::AddStreamingSite(read(site, SITE)?, None),
            ["add-streaming-site", site, address] => {
                Self::AddStreamingSite(read(site, SITE)?, Some(read_address(address)?))
            }
            ["remove-streaming-site", site] => Self::RemoveStreamingSite(read(site, SITE)?, None),
            ["remove-streaming-site", site, address] => {
                Self::RemoveStreamingSite(read(site, SITE)?, Some(read_address(address)?))
            }
            ["delete-streaming-site", site, address] => {
                Self::DeleteStreamingSite(read(site, SITE)?, read_address(address)?)
            }
            ["reset-streaming-sites"] => Self::ResetStreamingSites,
            ["blocklists"] => Self::Blocklists,
            ["add-blocklist", list] => Self::AddBlocklist(read(list, LIST)?),
            ["remove-blocklist", list] => Self::RemoveBlocklist(read(list, LIST)?),
            ["update-blocklists"] => Self::UpdateBlocklists,
            ["new-session"] => Self::NewSession,
            ["privacy"] => Self::Privacy(None),
            ["privacy", app] => Self::Privacy(Some(read(app, APP_PATH)?)),
            ["warnings"] => Self::Warnings,
            ["dismiss", app] => Self::Dismiss(read(app, APP_PATH)?, None),
            ["dismiss", app, to] => Self::Dismiss(read(app, APP_PATH)?, Some(read_destination(to, notes)?)),
            ["explain", app, to] => Self::Explain(read(app, APP_PATH)?, read_destination(to, notes)?),
            ["prompts"] => Self::Prompts,
            ["prompt", name] => Self::Prompt { prompt: read_prompt(name)?, with_data: false },
            ["prompt", name, "--with-data"] => Self::Prompt { prompt: read_prompt(name)?, with_data: true },
            ["blocklist-format"] => Self::BlocklistFormat,
            ["check-blocklist", file] => Self::CheckBlocklist(file.into()),
            ["import-blocklist", name, file] => Self::ImportBlocklist(read(name, LIST_NAME)?, file.into()),
            ["show-blocklist", name] => Self::ShowBlocklist(read(name, LIST_NAME)?),
            ["remove-from-blocklist", name, entry] => {
                Self::RemoveFromBlocklist(read(name, LIST_NAME)?, entry.to_string())
            }
            ["delete-blocklist", list] => Self::DeleteBlocklist(read(list, LIST)?),
            ["ai-apps"] => Self::AiApps,
            ["add-ai-app", app] => Self::AddAiApp(read(app, APP_PATH)?),
            ["remove-ai-app", app] => Self::RemoveAiApp(read(app, APP_PATH)?),
            ["ai-changes"] => Self::AiChanges,
            ["undo"] => Self::Undo(Undo::Latest),
            ["undo", "all"] => Self::Undo(Undo::All),
            ["undo", ref line @ ..] => Self::Undo(Undo::Line(read(&line.join(" "), CHANGE)?)),
            ["keep-log"] => Self::LogLimit,
            ["keep-log", ref limit @ ..] => Self::KeepLog(read(&limit.join(" "), KEEP_LOG)?),
            ["strict", "on"] => Self::Strict(true),
            ["strict", "off"] => Self::Strict(false),
            ["settings"] => Self::Settings,
            ["set", name, value] => Self::Set(Setting::parse(name, value).map_err(WrongArguments)?),
            ["do", ref steps @ ..] if !steps.is_empty() => {
                Self::Do(steps.iter().map(|step| Step::parse_text(step, notes)).collect::<Result<_>>()?)
            }
            _ => return Err(usage(&words)),
        })
    }

    /// Whether it can be for another profile than the one in use.
    pub(crate) fn is_about_rules(&self) -> bool {
        matches!(
            self,
            Self::Rules
                | Self::RuleUses
                | Self::Add(_)
                | Self::Remove(..)
                | Self::RemoveRule(_)
                | Self::Slow(_)
                | Self::FullSpeed(..)
                | Self::SlowStreaming(_)
                | Self::Pause(_)
                | Self::Unpause(..)
                | Self::UseProxy(_)
                | Self::ForgetProxy(..)
        )
    }

    /// Whether it can't be one of several.
    fn is_for_itself(&self) -> bool {
        matches!(
            self,
            Self::Help
                | Self::AllHelp
                | Self::Run
                | Self::Do(_)
                | Self::Set(_)
                | Self::Quit
                | Self::Uninstall { .. }
                | Self::Start
                | Self::Report { .. }
                | Self::Reset(_)
                | Self::Export(_)
                | Self::Import(_)
        )
    }

    /// Whether it needs an administrator.
    pub fn is_change(&self) -> bool {
        match self {
            Self::Do(steps) => steps.iter().any(|step| step.command.is_change()),
            Self::Help
            | Self::AllHelp
            | Self::Run
            | Self::Status
            | Self::Rules
            | Self::RuleUses
            | Self::Profiles
            | Self::Proxies
            | Self::TestProxy(_)
            | Self::StreamingSites
            | Self::Blocklists
            | Self::UpdateBlocklists
            | Self::BlocklistFormat
            | Self::CheckBlocklist(_)
            | Self::ShowBlocklist(_)
            | Self::Data
            | Self::DataOfHosts
            | Self::DataOfDays(_)
            | Self::NewSession
            | Self::Privacy(_)
            | Self::Warnings
            | Self::Dismiss(..)
            | Self::Explain(..)
            | Self::Prompts
            | Self::Prompt { .. }
            | Self::AiApps
            | Self::AiChanges
            | Self::LogLimit
            | Self::About
            | Self::Report { .. }
            | Self::Schedules
            | Self::Version
            | Self::Settings
            | Self::Set(_)
            | Self::Reset(Reset::Settings)
            | Self::Export(_)
            | Self::Log(_) => false,
            _ => true,
        }
    }
}

fn read_prompt(name: &str) -> Result<Prompt> {
    settings::read(name, &Prompt::ALL).map_err(WrongArguments)
}

/// Reads what a data limit is about: an app, a site, or a site in an app.
fn read_part(words: &[&str]) -> Result<Part> {
    let read_site = |text: &str| match text {
        "*" => Ok(Host::Any),
        _ => typed_site(text).map_err(|_| WrongArguments(wrong_address(text, APP_OR_SITE))),
    };
    match words {
        [] => Ok(Part::EVERYTHING),
        [app] if AppPath::is_begun_by(app) => Ok(Part { app: read(app, APP)?, site: Host::Any }),
        [site] => Ok(Part { app: App::Any, site: read_site(site)? }),
        [app, site] => Ok(Part { app: read(app, APP)?, site: read_site(site)? }),
        [_, _, other, ..] => Err(WrongArguments(format!("“{other}” is too much. Name an app, a site or both."))),
    }
}

const EVERYTHING: Destination = Destination::EVERYTHING;

impl LogRequest {
    fn parse(words: &[&str]) -> Result<Self> {
        let (mut days, mut filter, mut form) = (Days::Last(1), Filter::default(), LogForm::default());
        let mut words = words.iter().peekable();
        while let Some(&word) = words.next() {
            let mut value = || words.next().copied().ok_or_else(|| needs_value(word));
            match word {
                "--search" => filter.search = value()?.to_string(),
                "--regex" => (filter.search, filter.is_regex) = (value()?.to_string(), true),
                "--regex-in" => {
                    let column = read(value()?, COLUMN)?;
                    filter.columns.push((column, value()?.to_string()));
                }
                "--sort" => filter.order = read(value()?, COLUMN)?,
                "--group-by" => {
                    let by = read(value()?, GROUP)?;
                    (form, filter.by_day) = (LogForm::Groups(by), by == GroupBy::Date);
                }
                "--country" => filter.country = Some(read(value()?, COUNTRY)?),
                "--no-browsers" => filter.without_browsers = true,
                "--no-blocked" | "--only-blocked" => {
                    let only = if word == "--only-blocked" { Action::Block } else { Action::Allow };
                    if filter.only.replace(only).is_some_and(|other| other != only) {
                        let problem = "--only-blocked and --no-blocked are opposites, so use only one of them.";
                        return Err(WrongArguments(problem.to_string()));
                    }
                }
                "--new" => filter.without_exported = true,
                "--by-domain" => filter.by_domain = true,
                "--no-addresses" => filter.without_addresses = true,
                "--faster-than" => {
                    let speed = value()?.to_string();
                    let unit = words.next_if(|word| ["Mbit/s", "MB/s"].contains(word)).copied();
                    let unit = unit.or((!speed.contains(' ')).then_some("Mbit/s"));
                    let with_unit = unit.map_or(speed.clone(), |unit| format!("{speed} {unit}"));
                    filter.faster_than =
                        Some(with_unit.parse().map_err(|_| read::<Speed>(&speed, SPEED).unwrap_err())?);
                }
                "--for-ai" => form = LogForm::ForAi,
                "--by-country" => form = LogForm::ByCountry,
                _ => {
                    let last = words.next_if(|word| **word == "to").map(|_| words.next().copied().unwrap_or_default());
                    days = read_days(&last.map_or(word.to_string(), |last| format!("{word} to {last}")))?;
                }
            }
        }
        filter.problem().map_or(Ok(()), |problem| Err(WrongArguments(problem)))?;
        if filter.without_addresses && !matches!(form, LogForm::Table | LogForm::ForAi) {
            // A group can have an address as its name.
            let problem = "--no-addresses is only for the list of connections and --for-ai.";
            return Err(WrongArguments(problem.to_string()));
        }
        Ok(Self { days, filter, form })
    }
}

/// Takes an option with its value out of the arguments, wherever it is.
fn take(words: &mut Vec<String>, option: &str) -> Result<Option<String>> {
    let Some(at) = words.iter().position(|word| word == option) else { return Ok(None) };
    words.remove(at);
    if at < words.len() { Ok(Some(words.remove(at))) } else { Err(needs_value(option)) }
}

/// The words before and after this one. None if there aren't any.
fn split_at<'a, 'b>(words: &'a [&'b str], word: &str) -> Option<(&'a [&'b str], &'a [&'b str])> {
    let at = words.iter().position(|other| *other == word).filter(|at| *at > 0 && at + 1 < words.len())?;
    Some((&words[..at], &words[at + 1..]))
}

fn read<T: FromStr>(text: &str, expected: &str) -> Result<T> {
    text.parse().map_err(|_| WrongArguments(format!("“{text}” isn’t {expected}.")))
}

fn read_days(text: &str) -> Result<Days> {
    let days = read(text, DAYS_OR_FILTER)?;
    if let Days::Between(first, last) = days {
        first.check().and_then(|()| last.check()).map_err(WrongArguments)?;
    }
    Ok(days)
}

fn read_network(name: &str) -> Result<String> {
    let problem = "The network needs a name on a single line, such as Home.";
    network_name(name).map(str::to_string).ok_or_else(|| WrongArguments(problem.to_string()))
}

fn read_times(text: &str) -> Result<Schedule> {
    let times = read(text, SCHEDULE)?;
    if text.split(' ').next_back().is_some_and(are_ambiguous) {
        let problem = "It begins and ends at the same time. For a whole day, write 00:00-24:00.";
        return Err(WrongArguments(problem.to_string()));
    }
    Ok(times)
}

fn read_address(text: &str) -> Result<Host> {
    typed_address(text).map_err(|_| WrongArguments(wrong_address(text, "an address such as *.example.com")))
}

/// People also copy a web address from their browser. It stands for its host.
fn read_destination(text: &str, notes: &mut Vec<String>) -> Result<Destination> {
    if let Ok(destination) = text.parse() {
        return Ok(destination);
    }
    let destination = host_in(text).and_then(|host| host.parse::<Destination>().ok());
    let destination = destination.ok_or_else(|| WrongArguments(wrong_address(text, DESTINATION)))?;
    notes.push(format!("This is for {destination}, the host in the web address."));
    Ok(destination)
}

/// The host in a web address, with its port if there is one. Browsers often show the address without its start. None for
/// what looks like a range, such as `10.0.0.0/33`.
fn host_in(address: &str) -> Option<&str> {
    let rest = without_scheme(address);
    let is_length = |path: &str| path.bytes().all(|byte| byte.is_ascii_digit());
    if rest == address && address.split_once('/').is_none_or(|(_, path)| is_length(path)) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host); // the name of a user can be before it
    Some(host.strip_prefix('[').and_then(|host| host.strip_suffix(']')).unwrap_or(host))
}

/// Says what someone should have written instead of this address.
pub(crate) fn wrong_address(text: &str, expected: &str) -> String {
    let host = host_in(text).unwrap_or(text);
    if host.contains('.') && host.contains(|letter: char| letter.is_alphabetic() && !letter.is_ascii()) {
        let example = "such as xn--mnchen-3ya.de for münchen.de";
        return format!("“{text}” has other letters than a to z. Write its xn-- form, {example}.");
    }
    format!("“{text}” isn’t {expected}.")
}

/// Destinations, or sites whose hosts Doorman knows.
fn read_places(places: &[&str], notes: &mut Vec<String>) -> Result<Vec<Destination>> {
    let hosts = places.iter().flat_map(|place| hosts_of(place).map_or(vec![*place], <[_]>::to_vec));
    let places: Vec<Destination> = hosts.map(|host| read_destination(host, notes)).collect::<Result<_>>()?;
    if places.contains(&Destination::CALLS) {
        return Err(WrongArguments("Doorman can block calls, but not slow them down.".to_string()));
    }
    Ok(places)
}

/// A whole site can have any of its web addresses, as for a data limit. Nothing stands for everywhere.
fn read_proxy_places(places: &[&str]) -> Result<Vec<ProxyPlace>> {
    if places.is_empty() {
        return Ok(vec![ProxyPlace::EVERYWHERE]);
    }
    let read = |place: &&str| match (place.parse(), typed_site(place)) {
        (Ok(ProxyPlace::To(Destination { port: None, host })), Ok(site)) if host != Host::Any => {
            Ok(ProxyPlace::To(Destination { host: site, port: None }))
        }
        (Ok(place), _) => Ok(place),
        (Err(_), Ok(host)) => Ok(ProxyPlace::To(Destination { host, port: None })),
        (Err(_), Err(_)) => read(place, PROXY_PLACE),
    };
    places.iter().map(read).collect()
}

/// The same for a speed limit, where a name without a dot is always that of a site.
fn read_places_to_slow(places: &[&str], notes: &mut Vec<String>) -> Result<Vec<Destination>> {
    let is_name = |place: &str| {
        let destination = host_in(place).unwrap_or(place).parse();
        matches!(destination, Ok(Destination { host: Host::Name(name), .. }) if !name.as_str().contains('.'))
    };
    if let Some(place) = places.iter().find(|place| hosts_of(place).is_none() && is_name(place)) {
        let example = Site::named(place).map_or("example.com".to_string(), |site| format!("site:{}", site.address()));
        let expected = format!("an address such as {example}, or a streaming site such as YouTube");
        return Err(WrongArguments(format!("“{place}” isn’t {expected}.")));
    }
    read_places(places, notes)
}

/// None if there are too few or too many words.
fn parse_rule(words: &[&str], notes: &mut Vec<String>) -> Result<Option<Rule>> {
    let at = words.iter().position(|word| *word == "until").unwrap_or(words.len());
    let until = match words[at..] {
        [] => None,
        ["until", end @ ("quit" | "restart")] => Some(read(end, TIME)?),
        ["until", time] if !time.contains(' ') => Some(End::At(next(time)?)),
        ["until", ref moment @ ..] if !moment.is_empty() => Some(read(&moment.join(" "), TIME)?),
        _ => return Ok(None),
    };
    let (action, app, destination) = match words[..at] {
        [action, app] => (action, app, EVERYTHING),
        [action, app, destination] => (action, app, read_destination(destination, notes)?),
        _ => return Ok(None),
    };
    let app = read(app, APP)?;
    if app == App::Any && until == Some(End::Quit) {
        return Err(WrongArguments("Which app should quit? “*” stands for all of them.".to_string()));
    }
    if app == App::Any && destination == Destination::CALLS {
        let problem = format!("Whose calls? “*” stands for every app, and so for VPNs and the {PC}’s clock too.");
        return Err(WrongArguments(problem));
    }
    Ok(Some(Rule { action: read(action, "allow or block")?, app, destination, until }))
}

/// The next time that clocks show this, today or tomorrow.
fn next(time: &str) -> Result<Moment> {
    let now = Moment::now();
    let today: Moment = format!("{} {time}", now.day).parse().map_err(|_| read::<End>(time, TIME).unwrap_err())?;
    Ok(if today > now { today } else { Moment { day: now.day.next(), ..today } })
}

fn needs_value(option: &str) -> WrongArguments {
    WrongArguments(format!("{option} needs a value."))
}

/// Shows how to use the command that the words begin with.
fn usage(words: &[&str]) -> WrongArguments {
    let command = words.first().copied().unwrap_or_default();
    let is_about_it =
        |line: &&str| line.trim().strip_prefix("doorman ").and_then(|rest| rest.split(' ').next()) == Some(command);
    let (commands, _) = HELP.split_once("WHAT THE WORDS MEAN").unwrap_or((HELP.as_str(), ""));
    let lines: Vec<&str> = commands.lines().filter(is_about_it).collect();
    WrongArguments(if lines.is_empty() {
        format!("There is no command “{command}”.")
    } else {
        format!("This is how it works:\n{}", lines.join("\n"))
    })
}

impl fmt::Display for WrongArguments {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}\nTo see all commands: doorman help all", self.0)
    }
}

impl Error for WrongArguments {}
