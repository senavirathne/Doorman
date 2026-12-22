//! Doorman decides which Mac apps may connect to the internet.
//!
//! `doorman run` is the firewall. launchd keeps it running as root. The other commands read or change
//! the rules file, which the firewall reads for each connection. `doorman` alone shows the usage.

#[cfg(target_os = "macos")]
mod macos;

use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use doorman::{
    ACTIVITY_SOCKET, Activity, App, BlocklistStatus, COUNTRIES, Command, Countries, LoggedConnection, Options,
    Profiles, Router, Rule, RulesFile, SpeedLimit, Subscriptions, csv, size, summarize,
};

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::FAILURE;
        }
    };
    match perform(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            eprintln!("doorman: {error}\nOnly root may do this: put sudo in front of the command.");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("doorman: {error}");
            ExitCode::FAILURE
        }
    }
}

fn perform(options: Options) -> io::Result<()> {
    let profiles = Profiles::new(&options.rules);
    let file = RulesFile::new(options.rules);
    match options.command {
        Command::Run => run(file),
        Command::Rules => io::stdout().write_all(file.load()?.to_string().as_bytes()),
        Command::Add(rule) => file.change(|rules| rules.add(Rule { app: real(rule.app), ..rule })),
        Command::Remove(app, destination) => {
            let app = real(app);
            if file.change(|rules| rules.remove(&app, &destination))? {
                return Ok(());
            }
            Err(io::Error::new(io::ErrorKind::NotFound, format!("there is no rule for {app} {destination}")))
        }
        Command::RemoveRule(rule) => {
            if file.change(|rules| rules.remove_rule(&rule))? {
                return Ok(());
            }
            Err(io::Error::new(io::ErrorKind::NotFound, format!("there is no rule {rule}")))
        }
        Command::Profiles => profiles.list()?.iter().try_for_each(|profile| writeln!(io::stdout(), "{profile}")),
        Command::AddProfile(name, kind) => profiles.add(&name, kind),
        Command::UseProfile(name) => profiles.switch_to(&name),
        Command::RemoveProfile(name) => profiles.remove(&name),
        Command::Schedule(name, schedule) => profiles.rules(&name)?.change(|rules| rules.set_schedule(schedule)),
        Command::Slow(limits) => file.change(|rules| {
            for limit in limits {
                rules.add_speed_limit(SpeedLimit { app: real(limit.app), ..limit });
            }
        }),
        Command::FullSpeed(app, destination) => {
            let app = real(app);
            if file.change(|rules| rules.remove_speed_limit(&app, &destination))? {
                return Ok(());
            }
            Err(io::Error::new(io::ErrorKind::NotFound, format!("there is no speed limit for {app} {destination}")))
        }
        Command::Limit(name, limit) => profiles.rules(&name)?.change(|rules| rules.set_limit(limit)),
        Command::AddNetwork(name, network, router) => {
            let router = router.map_or_else(current_router, Ok)?;
            let network = format!("{router} {network}").parse().map_err(io::Error::other)?;
            profiles.add_network(&name, network)
        }
        Command::RemoveNetwork(name, network) => {
            if profiles.remove_network(&name, &network)? {
                return Ok(());
            }
            Err(io::Error::new(io::ErrorKind::NotFound, format!("{name} has no network {network}")))
        }
        Command::Blocklists => show_blocklists(),
        Command::AddBlocklist(address) => Subscriptions::new(file.path()).add(&address),
        Command::RemoveBlocklist(address) => {
            if Subscriptions::new(file.path()).remove(&address)? {
                return Ok(());
            }
            Err(io::Error::new(io::ErrorKind::NotFound, format!("there is no blocklist {address}")))
        }
        Command::Data => show_data(),
        Command::Log(days) => {
            let log = LoggedConnection::read(ACTIVITY_SOCKET, days).map_err(explain_if_off)?;
            let countries = Countries::load(COUNTRIES).unwrap_or_default();
            io::stdout().write_all(csv(&summarize(&log), &countries).as_bytes())
        }
    }
}

fn show_blocklists() -> io::Result<()> {
    let lists = BlocklistStatus::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
    lists.iter().try_for_each(|BlocklistStatus { address, hosts, updated, problem }| {
        let updated = updated.map_or("never updated".to_string(), |updated| format!("updated {updated}"));
        let problem = problem.as_ref().map_or(String::new(), |problem| format!(" ({problem})"));
        writeln!(io::stdout(), "{address}: {hosts} hosts, {updated}{problem}")
    })
}

fn current_router() -> io::Result<Router> {
    let routers = Router::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
    routers.first().copied().ok_or_else(|| io::Error::other("this Mac isn't on a network"))
}

/// The apps that have used the most today come first.
fn show_data() -> io::Result<()> {
    let mut data = Activity::read(ACTIVITY_SOCKET).map_err(explain_if_off)?.data;
    data.sort_by_key(|data| std::cmp::Reverse((data.today, data.this_month)));
    data.iter().try_for_each(|data| {
        let (today, month) = (size(data.today), size(data.this_month));
        writeln!(io::stdout(), "{today:>10} today {month:>10} this month  {}", data.app)
    })
}

fn explain_if_off(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => io::Error::other("the firewall is off"),
        _ => error,
    }
}

/// Follows symbolic links, such as those in Homebrew's bin folder, because macOS reports the real path.
fn real(app: App) -> App {
    let App::At(path) = &app else { return app };
    let target = fs::canonicalize(path.as_str()).ok().and_then(|target| target.to_str()?.parse().ok());
    target.map_or(app, App::At)
}

#[cfg(target_os = "macos")]
fn run(file: RulesFile) -> io::Result<()> {
    macos::run(file)
}

#[cfg(not(target_os = "macos"))]
fn run(_: RulesFile) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "the firewall runs only on macOS"))
}
