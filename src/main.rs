//! Doorman asks before a Mac app connects to the internet, and remembers the answer.
//!
//! `doorman run` is the firewall. launchd keeps it running as root. The other commands read or change
//! the rules file, which the firewall reads for each connection. `doorman` alone shows the usage.

#[cfg(target_os = "macos")]
mod macos;

use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use doorman::{App, Command, Options, Profiles, Rule, RulesFile};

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
        Command::Profiles => profiles.list()?.iter().try_for_each(|profile| writeln!(io::stdout(), "{profile}")),
        Command::AddProfile(name, kind) => profiles.add(&name, kind),
        Command::UseProfile(name) => profiles.switch_to(&name),
        Command::RemoveProfile(name) => profiles.remove(&name),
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
