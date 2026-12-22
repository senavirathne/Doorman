use std::fmt;
use std::path::PathBuf;

use crate::{
    App, Destination, End, Kind, Limit, ListName, ListSource, Moment, ProfileName, Router, Rule, Schedule, SpeedLimit,
};

/// Only root may change it, so an app can't allow itself.
pub const RULES: &str = "/etc/doorman.rules";

/// The command line: `doorman [--rules <file>] <command>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub rules: PathBuf,
    pub command: Command,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Run,
    Rules,
    Add(Rule),
    Remove(App, Destination),
    /// Only this one, as `Rules` shows it.
    RemoveRule(Rule),
    Profiles,
    AddProfile(ProfileName, Kind),
    UseProfile(ProfileName),
    RemoveProfile(ProfileName),
    Schedule(ProfileName, Option<Schedule>),
    Limit(ProfileName, Option<Limit>),
    Slow(Vec<SpeedLimit>),
    /// Remove the speed limit.
    FullSpeed(App, Destination),
    /// Use the profile on the network with this name and router. Without a router, that is the network that this
    /// Mac is on.
    AddNetwork(ProfileName, String, Option<Router>),
    RemoveNetwork(ProfileName, String),
    Blocklists,
    /// Use a public list, or one that was imported before.
    AddBlocklist(ListSource),
    RemoveBlocklist(ListSource),
    /// Add the list in this file, or replace the one with this name.
    ImportBlocklist(ListName, PathBuf),
    DeleteBlocklist(ListName),
    Data,
    /// The connections of so many days, today included.
    Log(u16),
}

/// The arguments were wrong. Displays the usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage;

impl Options {
    pub fn parse<I, S>(arguments: I) -> Result<Self, Usage>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let arguments: Vec<S> = arguments.into_iter().collect();
        let arguments: Vec<&str> = arguments.iter().map(AsRef::as_ref).collect();
        let (rules, words) = match arguments.as_slice() {
            ["--rules", rules, words @ ..] => (*rules, words),
            words => (RULES, words),
        };
        let command = match words {
            ["run"] => Command::Run,
            ["rules"] => Command::Rules,
            ["schedule", name, "never"] => Command::Schedule(name.parse().map_err(|_| Usage)?, None),
            ["schedule", name, times @ ..] => {
                let schedule = times.join(" ").parse().map_err(|_| Usage)?;
                Command::Schedule(name.parse().map_err(|_| Usage)?, Some(schedule))
            }
            ["slow", app, destination, "never"] => {
                Command::FullSpeed(app.parse().map_err(|_| Usage)?, destination.parse().map_err(|_| Usage)?)
            }
            ["slow", app, destinations @ .., "to", number, unit] if !destinations.is_empty() => {
                let limit = |destination| format!("{app} {destination} to {number} {unit}").parse().map_err(|_| Usage);
                Command::Slow(destinations.iter().map(limit).collect::<Result<_, _>>()?)
            }
            ["limit", name, "none"] => Command::Limit(name.parse().map_err(|_| Usage)?, None),
            ["limit", name, limit @ ..] => {
                Command::Limit(name.parse().map_err(|_| Usage)?, Some(limit.join(" ").parse().map_err(|_| Usage)?))
            }
            ["add-network", name, network] => {
                Command::AddNetwork(name.parse().map_err(|_| Usage)?, (*network).to_string(), None)
            }
            ["add-network", name, network, router] => {
                let router = router.parse().map_err(|_| Usage)?;
                Command::AddNetwork(name.parse().map_err(|_| Usage)?, (*network).to_string(), Some(router))
            }
            ["remove-network", name, network] => {
                Command::RemoveNetwork(name.parse().map_err(|_| Usage)?, (*network).to_string())
            }
            ["blocklists"] => Command::Blocklists,
            ["add-blocklist", list] => Command::AddBlocklist(list.parse().map_err(|_| Usage)?),
            ["remove-blocklist", list] => Command::RemoveBlocklist(list.parse().map_err(|_| Usage)?),
            ["import-blocklist", name, file] => {
                Command::ImportBlocklist(name.parse().map_err(|_| Usage)?, PathBuf::from(file))
            }
            ["delete-blocklist", name] => Command::DeleteBlocklist(name.parse().map_err(|_| Usage)?),
            ["data"] => Command::Data,
            ["log"] => Command::Log(1),
            ["log", days] => Command::Log(days.parse().map_err(|_| Usage)?),
            ["profiles"] => Command::Profiles,
            ["profile", name] => Command::UseProfile(name.parse().map_err(|_| Usage)?),
            ["add-profile", name, kind] => {
                Command::AddProfile(name.parse().map_err(|_| Usage)?, kind.parse().map_err(|_| Usage)?)
            }
            ["remove-profile", name] => Command::RemoveProfile(name.parse().map_err(|_| Usage)?),
            ["remove", rule @ ..] if matches!(rule, ["allow" | "block", ..]) => Command::RemoveRule(parse_rule(rule)?),
            ["remove", app] => remove(app, "*")?,
            ["remove", app, destination] => remove(app, destination)?,
            rule => Command::Add(parse_rule(rule)?),
        };
        Ok(Self { rules: rules.into(), command })
    }
}

fn remove(app: &str, destination: &str) -> Result<Command, Usage> {
    Ok(Command::Remove(app.parse().map_err(|_| Usage)?, destination.parse().map_err(|_| Usage)?))
}

fn parse_rule(words: &[&str]) -> Result<Rule, Usage> {
    let (rule, until) = match words {
        [.., "until"] => return Err(Usage),
        [rule @ .., "until", end @ ("quit" | "restart")] => (rule, Some(end.parse().map_err(|_| Usage)?)),
        [rule @ .., "until", time] => (rule, Some(End::At(next(time)?))),
        [rule @ .., "until", day, time] => (rule, Some(format!("{day} {time}").parse().map_err(|_| Usage)?)),
        rule => (rule, None),
    };
    let (action, app, destination) = match rule {
        [action, app] => (action, app, &"*"),
        [action, app, destination] => (action, app, destination),
        _ => return Err(Usage),
    };
    let (action, app) = (action.parse().map_err(|_| Usage)?, app.parse().map_err(|_| Usage)?);
    if app == App::Any && until == Some(End::Quit) {
        return Err(Usage);
    }
    Ok(Rule { action, app, destination: destination.parse().map_err(|_| Usage)?, until })
}

/// The next time that clocks show this, today or tomorrow.
fn next(time: &str) -> Result<Moment, Usage> {
    let now = Moment::now();
    let today: Moment = format!("{} {time}", now.day).parse().map_err(|_| Usage)?;
    Ok(if today > now { today } else { Moment { day: now.day.next(), ..today } })
}

impl fmt::Display for Usage {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(
            "\
usage:
  doorman rules                            show the rules
  doorman allow <app> [<destination>]      let an app connect
  doorman block <app> [<destination>]      stop an app from connecting
  doorman remove <app> [<destination>]     remove a rule
  doorman slow <app> <destination> to <speed>
                                           slow them down, such as to 1.1 Mbit/s
  doorman slow <app> <destination> never   let them be fast again
  doorman profiles                         show the profiles, with a star at the one in use
  doorman profile <name>                   use another profile
  doorman add-profile <name> <kind>        add a profile
  doorman remove-profile <name>            remove a profile
  doorman limit <name> <amount>            limit its data, such as 500 MB a day, 5 GB a month or none
  doorman schedule <name> <times>          use it at times such as mon-fri 09:00-17:00, or never
  doorman add-network <name> <network>     use it on this network, which you give a name
  doorman remove-network <name> <network>  no longer use it there
  doorman blocklists                       show the blocklists in use
  doorman add-blocklist <list>             use a public list by its https address, or an imported one by its name
  doorman remove-blocklist <list>          no longer use it
  doorman import-blocklist <name> <file>   add or replace a list of your own, such as from an AI, and use it
  doorman delete-blocklist <name>          delete a list of your own
  doorman data                             show how much data each app has used
  doorman log [<days>]                     show the connections of today, or of the last days, as a table
  doorman run                              run the firewall (the installer sets this up)

<app> is the full path of a program, an app or a folder, or \"*\" for every app.
<destination> is example.com, \"*.example.com\" for all names below it too, or an IP address, with or
without a port such as example.com:443. Leave it out for every destination.
In both, * stands for any characters, such as \"/Applications/Adobe*\", \"ads*.example.com\" or \"203.0.113.*\".
A rule can end: add \"until 18:00\", \"until quit\" (when the app quits) or \"until restart\" (of the Mac).
<kind> is allow-list (only what you allow may connect), block-list (everything but what you block may
connect) or ask (Doorman asks about each new app).

example: sudo doorman block \"/Applications/Google Chrome.app\" \"*.doubleclick.net\"",
        )
    }
}
