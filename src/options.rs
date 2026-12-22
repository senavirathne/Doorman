use std::fmt;
use std::path::PathBuf;

use crate::{App, Destination, Kind, ProfileName, Rule, Schedule};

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
    Profiles,
    AddProfile(ProfileName, Kind),
    UseProfile(ProfileName),
    RemoveProfile(ProfileName),
    Schedule(ProfileName, Option<Schedule>),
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
            ["data"] => Command::Data,
            ["log"] => Command::Log(1),
            ["log", days] => Command::Log(days.parse().map_err(|_| Usage)?),
            ["profiles"] => Command::Profiles,
            ["profile", name] => Command::UseProfile(name.parse().map_err(|_| Usage)?),
            ["add-profile", name, kind] => {
                Command::AddProfile(name.parse().map_err(|_| Usage)?, kind.parse().map_err(|_| Usage)?)
            }
            ["remove-profile", name] => Command::RemoveProfile(name.parse().map_err(|_| Usage)?),
            [verb, app] => about(verb, app, "*")?,
            [verb, app, destination] => about(verb, app, destination)?,
            _ => return Err(Usage),
        };
        Ok(Self { rules: rules.into(), command })
    }
}

fn about(verb: &str, app: &str, destination: &str) -> Result<Command, Usage> {
    let app = app.parse().map_err(|_| Usage)?;
    let destination = destination.parse().map_err(|_| Usage)?;
    if verb == "remove" {
        return Ok(Command::Remove(app, destination));
    }
    let action = verb.parse().map_err(|_| Usage)?;
    Ok(Command::Add(Rule { action, app, destination }))
}

impl fmt::Display for Usage {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(
            "\
usage:
  doorman rules                         show the rules
  doorman allow <app> [<destination>]   let an app connect
  doorman block <app> [<destination>]   stop an app from connecting
  doorman remove <app> [<destination>]  remove a rule
  doorman profiles                      show the profiles, with a star at the one in use
  doorman profile <name>                use another profile
  doorman add-profile <name> <kind>     add a profile
  doorman remove-profile <name>         remove a profile
  doorman schedule <name> <times>       use a profile at set times, such as mon-fri 09:00-17:00, or never
  doorman data                          show how much data each app has used
  doorman log [<days>]                  show the connections of today, or of the last days, as a table
  doorman run                           run the firewall (the installer sets this up)

<app> is the full path of a program, an app or a folder, or \"*\" for every app.
<destination> is example.com, \"*.example.com\" or an IP address, with or without a port such as
example.com:443. Leave it out for every destination.
<kind> is allow-list (only what you allow may connect), block-list (everything but what you block may
connect) or ask (Doorman asks about each new app).

example: sudo doorman block \"/Applications/Google Chrome.app\" \"*.doubleclick.net\"",
        )
    }
}
