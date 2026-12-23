//! Doorman decides which Mac apps may connect to the internet.
//!
//! `doorman run` is the firewall. launchd keeps it running as root. The other commands show what it does, and change
//! its rules, profiles and blocklists, which it reads again whenever they change.

#[cfg(target_os = "macos")]
mod macos;

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use doorman::{
    ACTIVITY_SOCKET, Activity, AiApps, AiChanges, App, BlocklistStatus, COUNTRIES, Command, Connection, Countries,
    DayUse, Exported, HELP, ListName, ListSource, ListsInUse, LogForm, LogLimit, LogRequest, LoggedConnection, Moment,
    Options, OwnList, OwnLists, Pause, Profiles, RULES, Router, Rule, RulesFile, Settings, SpeedLimit, Status, Step,
    StreamingSites, ai_changes_text, blocklists_text, by_country, countries_csv, coverage_text, csv, data_of_days_csv,
    data_of_hosts_text, data_text, format_for_ai, group, groups_csv, listed, question_for_ai, restrict, rule_uses,
    rule_uses_text, streaming_sites_text, user_folder,
};

/// How far back it looks to say what a rule or a list is good for.
const DAYS_OF_LOG: u16 = 30;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = Options::parse(&arguments).map_err(io::Error::other).and_then(|options| run(options, &arguments));
    match result {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => {
            eprintln!("doorman: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS, // also if a program such as `head` has read enough
    }
}

/// Performs a command. If only root may do it, has macOS ask for an administrator's password.
fn run(options: Options, arguments: &[String]) -> io::Result<()> {
    let Options { rules, step } = options;
    let (is_change, is_undo) = (step.command.is_change(), matches!(step.command, Command::Undo(_)));
    match perform(step, &rules) {
        Err(error) if error.kind() != ErrorKind::PermissionDenied => Err(error),
        // Some changes need no password, so that an AI can make them.
        Err(_) if is_change && rules == Path::new(RULES) && restrict(ACTIVITY_SOCKET, arguments).is_ok() => {
            show(if is_undo {
                "Taken back\n"
            } else {
                "Done without the password. “doorman undo” takes it back.\n"
            })
        }
        Err(error) if is_change => {
            let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let answer = ask_administrator(&purpose(&words), &words);
            let answer = answer.map_err(|problem| match problem.kind() {
                ErrorKind::Unsupported => io::Error::other(format!("{error}\nPut sudo in front of the command.")),
                _ => problem,
            });
            show(&answer?)
        }
        Err(error) => Err(io::Error::other(format!("{error}\nOnly an administrator may see this."))),
        done => done,
    }
}

/// What macOS shows above the field for the password.
fn purpose(words: &[&str]) -> String {
    const LINES: usize = 12;
    let mut steps = match words {
        ["do", steps @ ..] => steps.iter().map(ToString::to_string).collect(),
        words => vec![words.join(" ")],
    };
    if steps.len() > LINES {
        let others = steps.len() - LINES;
        steps.truncate(LINES);
        steps.push(format!("and {others} other changes"));
    }
    format!("The command “doorman” will do this:\n{}", steps.join("\n"))
}

fn perform(Step { profile, command }: Step, rules: &Path) -> io::Result<()> {
    let profiles = Profiles::new(rules);
    let file = profile.map_or_else(|| Ok(RulesFile::new(rules)), |name| profiles.rules(&name))?;
    let (lists, own_lists) = (ListsInUse::new(rules), OwnLists::new(rules));
    let streaming_sites = StreamingSites::new(rules);
    match command {
        Command::Help => show(HELP),
        Command::Run => run_firewall(file),
        Command::Quit => quit(),
        Command::Start => start(),
        Command::Status => show_status(&profiles, &lists),
        Command::Rules => show(&file.load()?.to_string()),
        Command::RuleUses => show(&rule_uses_text(&rule_uses(&file.load()?, &read_log(DAYS_OF_LOG)?))),
        Command::Add(rule) => file.change(|rules| rules.add(Rule { app: rule.app.real(), ..rule })),
        Command::Remove(app, destination) => {
            let app = app.real();
            let is_removed = file.change(|rules| rules.remove(&app, &destination))?;
            expect(is_removed, || format!("there is no rule for {app} {destination}"))
        }
        Command::RemoveRule(rule) => {
            let is_removed = file.change(|rules| rules.remove_rule(&rule))?;
            expect(is_removed, || format!("there is no rule {rule}"))
        }
        Command::Slow(limits) => file.change(|rules| {
            for limit in limits {
                rules.add_speed_limit(SpeedLimit { app: limit.app.real(), ..limit });
            }
        }),
        Command::FullSpeed(app, destinations) => {
            let app = app.real();
            let is_removed = file.change(|rules| {
                destinations.iter().filter(|destination| rules.remove_speed_limit(&app, destination)).count() > 0
            })?;
            expect(is_removed, || format!("there is no such speed limit for {app}"))
        }
        Command::Pause(pauses) => file.change(|rules| {
            for pause in pauses {
                rules.add_pause(Pause { app: pause.app.real(), ..pause });
            }
        }),
        Command::Unpause(app, destinations) => {
            let app = app.real();
            let is_removed = file.change(|rules| {
                destinations.iter().filter(|destination| rules.remove_pause(&app, destination)).count() > 0
            })?;
            expect(is_removed, || format!("there is no such pause for {app}"))
        }
        Command::AiApps => {
            let apps = AiApps::new(rules).list()?;
            show(&apps.iter().map(|app| format!("{app}\n")).collect::<String>())
        }
        Command::AddAiApp(app) => match App::At(app).real() {
            App::At(app) => AiApps::new(rules).add(&app),
            _ => Ok(()),
        },
        Command::RemoveAiApp(app) => {
            expect(AiApps::new(rules).remove(&app)?, || format!("{app} isn't one of the apps for an AI"))
        }
        Command::AiChanges => show(&ai_changes_text(&AiChanges::new(rules).list()?)),
        Command::Undo(which) => {
            let count = AiChanges::new(rules).undo(&which)?;
            expect(count > 0, || "there is nothing to take back".to_string())?;
            show(&format!("Taken back: {count} {}\n", if count == 1 { "change" } else { "changes" }))
        }
        Command::Profiles => {
            let off = profiles.is_off().then(|| "No profile is in use, so Doorman is off.\n".to_string());
            let list = profiles.list()?;
            let lines = off.into_iter().chain(list.iter().map(|profile| format!("{profile}\n")));
            show(&lines.collect::<String>())
        }
        Command::AddProfile(name, kind) => profiles.add(&name, kind),
        Command::UseProfile(name) => profiles.switch_to(&name),
        Command::Off => profiles.switch_off(),
        Command::On => profiles.switch_on(),
        Command::RemoveProfile(name) => profiles.remove(&name),
        Command::ChangeKind(name, kind) => profiles.rules(&name)?.change(|rules| rules.set_kind(kind)),
        Command::Schedule(name, schedule) => profiles.rules(&name)?.change(|rules| rules.set_schedule(schedule)),
        Command::Limit(name, limit) => {
            let limit = limit.map(|limit| limit.starting(Moment::now()));
            profiles.rules(&name)?.change(|rules| rules.set_limit(limit))
        }
        Command::AddNetwork(name, network, router) => {
            let router = router.map_or_else(current_router, Ok)?;
            let network = format!("{router} {network}").parse().map_err(io::Error::other)?;
            profiles.add_network(&name, network)
        }
        Command::RemoveNetwork(name, network) => {
            expect(profiles.remove_network(&name, &network)?, || format!("{name} has no network {network}"))
        }
        Command::SlowStreaming(speed) => file.change(|rules| rules.set_streaming_speed(speed)),
        Command::StreamingSites => show(&streaming_sites_text(&streaming_sites.list()?)),
        Command::AddStreamingSite(site, host) => streaming_sites.add(&site, host.as_ref()),
        Command::RemoveStreamingSite(site, host) => {
            let from = host.as_ref().map_or(String::new(), |host| format!(" from {host}"));
            expect(streaming_sites.remove(&site, host.as_ref())?, || format!("{site}{from} isn't slowed down"))
        }
        Command::DeleteStreamingSite(site, host) => {
            expect(streaming_sites.delete(&site, &host)?, || format!("nobody has added {host} to {site}"))
        }
        Command::ResetStreamingSites => streaming_sites.reset(),
        Command::Blocklists => {
            let status = BlocklistStatus::read(ACTIVITY_SOCKET).unwrap_or_default();
            show(&blocklists_text(&lists.known()?, &own_lists.names()?, &status))
        }
        Command::AddBlocklist(source) => {
            if let ListSource::Own(name) = &source {
                own_lists.read(name)?;
            }
            lists.add(&source)
        }
        Command::RemoveBlocklist(source) => {
            expect(lists.remove(&source)?, || format!("the blocklist {source} isn't in use"))
        }
        Command::UpdateBlocklists => {
            BlocklistStatus::update(ACTIVITY_SOCKET).map_err(explain_if_off)?;
            let mut status = BlocklistStatus::read(ACTIVITY_SOCKET)?;
            while status.iter().any(|list| list.waits) {
                sleep(Duration::from_secs(1));
                status = BlocklistStatus::read(ACTIVITY_SOCKET)?;
            }
            show(&blocklists_text(&lists.known()?, &own_lists.names()?, &status))
        }
        Command::BlocklistFormat => show(&format!("{}\n", format_for_ai())),
        Command::CheckBlocklist(list) => show_coverage(&read_list(&list)?),
        Command::ImportBlocklist(name, list) => {
            let list = read_list(&list)?;
            let text = import_text(&name, &list);
            own_lists.save(&name, list)?;
            lists.add(&ListSource::Own(name))?;
            show(&text)
        }
        Command::ShowBlocklist(name) => show_coverage(&own_lists.read(&name)?),
        Command::RemoveFromBlocklist(name, entry) => {
            let mut list = own_lists.read(&name)?;
            let numbers: Vec<usize> = list.lines().filter(|line| line.text == entry).map(|line| line.number).collect();
            expect(!numbers.is_empty(), || format!("{entry} isn't on the list {name}"))?;
            numbers.into_iter().for_each(|number| list.remove_line(number));
            expect(list.lines().next().is_some(), || format!("it is the last entry, so delete the list {name}"))?;
            own_lists.save(&name, list)
        }
        Command::DeleteBlocklist(source) => {
            let has_file = if let ListSource::Own(name) = &source { own_lists.delete(name)? } else { false };
            expect(lists.forget(&source)? || has_file, || format!("there is no list {source}"))
        }
        Command::Data => show(&data_text(&Activity::read(ACTIVITY_SOCKET).map_err(explain_if_off)?)),
        Command::DataOfHosts => {
            let activity = Activity::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
            show(&data_of_hosts_text(&activity, Settings::load(&user_folder()).speed_unit))
        }
        Command::DataOfDays(days) => {
            show(&data_of_days_csv(&DayUse::read(ACTIVITY_SOCKET, days).map_err(explain_if_off)?))
        }
        Command::Log(request) => show_log(&request, &file),
        Command::LogLimit => show(&LogLimit::load(rules).to_string()),
        Command::KeepLog(change) => LogLimit::change(rules, change),
        Command::Settings => show(&Settings::load(&user_folder()).to_string()),
        Command::Set(setting) => {
            leave_out_sudo("each user has settings of their own")?;
            let mut settings = Settings::load(&user_folder());
            settings.set(setting);
            settings.save(&user_folder())
        }
        Command::Do(steps) => {
            for (index, step) in steps.into_iter().enumerate() {
                perform(step, rules).map_err(|error| in_step(index + 1, &error))?;
            }
            Ok(())
        }
    }
}

fn show(text: &str) -> io::Result<()> {
    io::stdout().write_all(text.as_bytes())
}

/// An error if what someone wants to remove isn't there.
fn expect(is_there: bool, mistake: impl FnOnce() -> String) -> io::Result<()> {
    if is_there { Ok(()) } else { Err(io::Error::new(ErrorKind::NotFound, mistake())) }
}

fn in_step(number: usize, error: &io::Error) -> io::Error {
    let others = if number == 1 { "Nothing has changed." } else { "The steps before it are done." };
    io::Error::new(error.kind(), format!("step {number}: {error}\n{others}"))
}

fn show_status(profiles: &Profiles, lists: &ListsInUse) -> io::Result<()> {
    let (list, current) = (profiles.list()?, profiles.current()?);
    let profile = list.iter().find(|profile| profile.name == current);
    let profile = profile.ok_or_else(|| io::Error::other("the profile in use is missing"))?;
    let activity = match Activity::read(ACTIVITY_SOCKET) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(error),
        activity => activity.ok(),
    };
    let routers = Router::read(ACTIVITY_SOCKET).unwrap_or_default();
    let speed_unit = Settings::load(&user_folder()).speed_unit;
    let status =
        Status { profile, activity: activity.as_ref(), blocklists: &lists.list()?, routers: &routers, speed_unit };
    show(&status.to_string())
}

/// An error for root, whose files the user couldn't change later.
fn leave_out_sudo(reason: &str) -> io::Result<()> {
    // SAFETY: this only returns a number.
    let is_root = unsafe { libc::geteuid() } == 0;
    if is_root { Err(io::Error::other(format!("leave out sudo, because {reason}"))) } else { Ok(()) }
}

fn show_log(LogRequest { days, filter, form }: &LogRequest, rules: &RulesFile) -> io::Result<()> {
    if filter.without_exported {
        leave_out_sudo("--new remembers for each user what they have seen")?;
    }
    let (log, rules) = (read_log(*days)?, rules.load()?);
    let countries = Countries::load(COUNTRIES).unwrap_or_default();
    let exported = Exported::new(user_folder());
    let are_blocked = |connections: &[Connection]| {
        rules.block(connections, &listed(ACTIVITY_SOCKET, connections).unwrap_or_default())
    };
    let summaries = filter.summarize(&log, &countries, &exported, are_blocked);
    show(&match form {
        LogForm::Table => csv(&summaries, &countries, filter.speed_over),
        LogForm::ForAi => question_for_ai(&summaries, &countries, filter.speed_over),
        LogForm::ByCountry => countries_csv(&by_country(&summaries, &countries)),
        LogForm::Groups(by) => groups_csv(&group(summaries.clone(), *by, &countries, filter), *by, filter.speed_over),
    })?;
    if filter.without_exported { exported.add(&summaries) } else { Ok(()) }
}

fn read_log(days: u16) -> io::Result<Vec<LoggedConnection>> {
    LoggedConnection::read(ACTIVITY_SOCKET, days).map_err(explain_if_off)
}

/// An error if there is nothing in it to block.
fn read_list(file: &Path) -> io::Result<OwnList> {
    let text = fs::read_to_string(file)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", file.display())))?;
    let list = OwnList::from(text.as_str());
    let has_lines = list.lines().next().is_some();
    if has_lines { Ok(list) } else { Err(io::Error::other(format!("{}: there is nothing to block", file.display()))) }
}

fn show_coverage(list: &OwnList) -> io::Result<()> {
    let log = LoggedConnection::read(ACTIVITY_SOCKET, DAYS_OF_LOG).ok();
    let coverage = log.as_ref().map(|log| list.coverage(log));
    show(&coverage_text(list, coverage.as_ref(), DAYS_OF_LOG))
}

/// Says which lines are left out.
fn import_text(name: &ListName, list: &OwnList) -> String {
    let count = list.lines().count();
    let mistakes = list.mistakes.iter();
    let mistakes =
        mistakes.map(|(number, line, mistake)| format!("Line {number} can't be used: {line}\n  {mistake}\n"));
    format!("{name}: {count} {}\n{}", if count == 1 { "entry" } else { "entries" }, mistakes.collect::<String>())
}

fn current_router() -> io::Result<Router> {
    let routers = Router::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
    routers.first().copied().ok_or_else(|| io::Error::other("this Mac isn't on a network"))
}

fn explain_if_off(error: io::Error) -> io::Error {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => io::Error::other("the firewall is off"),
        _ => error,
    }
}

#[cfg(target_os = "macos")]
use macos::{ask_administrator, quit, run as run_firewall, start};

#[cfg(not(target_os = "macos"))]
fn run_firewall(_: RulesFile) -> io::Result<()> {
    Err(io::Error::new(ErrorKind::Unsupported, "the firewall runs only on macOS"))
}

#[cfg(not(target_os = "macos"))]
fn quit() -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "macos"))]
fn start() -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "macos"))]
fn ask_administrator(_: &str, _: &[&str]) -> io::Result<String> {
    Err(ErrorKind::Unsupported.into())
}
