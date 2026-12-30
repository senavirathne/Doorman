//! Doorman decides which Mac apps may connect to the internet.
//!
//! `doorman run` is the firewall. launchd keeps it running as root. The other commands show what it does, and change
//! its rules, profiles and blocklists, which it reads again whenever they change.

#[cfg(target_os = "macos")]
mod macos;
mod sending;
#[cfg(windows)]
mod windows;

use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use doorman::{
    ACTIVITY_SOCKET, About, Activity, AiApps, AiChanges, AppPath, BE_ADMINISTRATOR, BlocklistStatus, Changes, Command,
    Connection, Contact, Countries, DayUse, Days, Destination, Dismissed, Exported, Facts, HELP, ListsInUse, Log,
    LogForm, LogLimit, LogRequest, LogSize, Moment, NotChanged, Options, OwnList, OwnLists, PC, Preview, ProblemReport,
    Problems, ProfileName, Profiles, Proxies, ProxyTest, Question, Reset, Router, RuleUses, Rules, RulesFile,
    SHORT_HELP, Settings, Snapshot, Snapshots, State, Status, Step, StreamingSites, Tallies, Timetable, VERSION,
    Warning, ai_changes_text, blocklists_text, by_country, change, contacts_csv, countries_csv, coverage_text,
    create_private, csv, data_of_days_csv, data_of_hosts_text, data_text, format_for_ai, group, groups_csv,
    how_to_go_back, is_other_user, is_root, latest_connections, listed, numbered, problems_path, prompts_text,
    proxies_text, question_for_ai, read_hidden, read_list, read_text, rule_uses_text, rules_path, schedule_text,
    streaming_sites_text, uninstalled_text, user_folder, warnings_text,
};

/// How far back it looks to say what a rule or a list is good for.
const DAYS_OF_LOG: u32 = 30;
/// How far back it looks for the connections of an app that has a problem.
const DAYS_OF_REPORT: u32 = 7;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = Options::parse(&arguments).map_err(io::Error::other).and_then(|options| {
        let notes: String = options.notes.iter().map(|note| format!("{note}\n")).collect();
        run(options, arguments)?;
        show(&notes)
    });
    match result {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => {
            eprintln!("doorman: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS, // also if a program such as `head` has read enough
    }
}

/// Performs a command. The firewall makes the changes to its own rules, once someone has approved them. Root may do
/// everything itself.
fn run(options: Options, arguments: Vec<String>) -> io::Result<()> {
    let Options { rules, mut step, .. } = options;
    let arguments = ask_for_secret(&mut step.command, arguments)?;
    let settings = settings_for(&rules);
    if let Command::Import(file) = &step.command {
        preview(&rules, settings, file)?;
    }
    let command = step.command.clone();
    if is_root() || rules != rules_path() || !command.is_change() {
        perform(step, &rules)?;
    } else {
        ask_for(step, &arguments, &rules, settings)?;
    }
    if is_other_user() || rules != rules_path() {
        return Ok(());
    }
    // The part that is the user's own
    match command {
        Command::Reset(what) => what.for_user(&user_folder()),
        Command::Import(file) => read_state(&file)?.settings.map_or(Ok(()), |settings| settings.save(&user_folder())),
        _ => Ok(()),
    }
}

/// Has the firewall make a change to its own rules.
fn ask_for(step: Step, arguments: &[String], rules: &Path, settings: Option<Settings>) -> io::Result<()> {
    let is_off = || io::Error::other(format!("the firewall is off, so {BE_ADMINISTRATOR}"));
    let has_shown_list = matches!(step.command, Command::Import(_));
    match change(ACTIVITY_SOCKET, arguments) {
        Ok(text) => show(&text),
        // Its password would show up in the list of programs.
        Err(NotChanged::Unheard(_)) if matches!(step.command, Command::AddProxy(..)) => Err(is_off()),
        // There is no firewall that could ask, or this user isn't an administrator, so macOS asks for the password of one.
        Err(NotChanged::Unheard(_)) => {
            let changes = Changes { rules, now: Moment::now(), router: &current_router, file: &read_text, settings };
            let question = Question::new(&step.real(), &changes, None, "").map_err(io::Error::other)?;
            let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let answer = ask_administrator(&question.for_password(has_shown_list).map_err(io::Error::other)?, &words);
            let has_no_way = |problem: &io::Error| problem.kind() == ErrorKind::Unsupported;
            show(&answer.map_err(|problem| if has_no_way(&problem) { is_off() } else { problem })?)
        }
        Err(problem) => Err(io::Error::other(problem)),
    }
}

/// Those of the user. Root has neither a menu nor a window, and neither have other rules than those in force.
fn settings_for(rules: &Path) -> Option<Settings> {
    (!is_other_user() && rules == rules_path()).then(|| Settings::load(&user_folder()))
}

/// Shows what loading a state changes.
fn preview(rules: &Path, settings: Option<Settings>, file: &Path) -> io::Result<()> {
    let (new, log) = (read_state(file)?, LogSize::read(ACTIVITY_SOCKET).ok());
    let Preview { changes, .. } =
        new.preview(&Snapshot::of(rules, settings, Moment::now())?, log.as_ref()).map_err(io::Error::other)?;
    show(&format!("Loading {} changes this:\n{}\n\n", file.display(), numbered(&changes)))
}

fn read_state(file: &Path) -> io::Result<Snapshot> {
    read_text(file)?.parse().map_err(io::Error::other)
}

/// Someone can leave out the password of a proxy, so that no shell remembers it and no list of programs shows it. Then they
/// type it here.
fn ask_for_secret(command: &mut Command, mut arguments: Vec<String>) -> io::Result<Vec<String>> {
    let Command::AddProxy(_, proxy) = command else { return Ok(arguments) };
    let Some(secret) = proxy.missing_secret() else { return Ok(arguments) };
    let is_address = |argument: &&mut String| argument.parse().as_ref() == Ok(&*proxy);
    let address = arguments.iter_mut().find(is_address).expect("the address is one of the arguments");
    let advice = format!("Run this command in a terminal yourself, because it asks for the {secret} then.");
    let typed = read_hidden(&format!("Its {secret}: ")).map_err(|_| io::Error::other(advice))?;
    proxy.add_secret(&typed).map_err(io::Error::other)?;
    *address = proxy.with_secrets();
    Ok(arguments)
}

fn perform(Step { profile, command }: Step, rules: &Path) -> io::Result<()> {
    let profiles = Profiles::new(rules);
    let file = |profile: Option<ProfileName>| match profile {
        Some(name) => profiles.rules(&name),
        None => Ok(RulesFile::new(rules)),
    };
    let (lists, own_lists) = (ListsInUse::new(rules), OwnLists::new(rules));
    match command {
        Command::Help => show(&SHORT_HELP),
        Command::AllHelp => show(&HELP),
        Command::Run => run_firewall(file(profile)?),
        Command::Quit => quit(),
        Command::Uninstall { everything } => {
            uninstall(everything)?;
            show(uninstalled_text(everything))
        }
        Command::Start => start(),
        Command::Status => show_status(&profiles, &lists),
        Command::Rules => show(&file(profile)?.load()?.to_string()),
        Command::RuleUses => {
            let rules = file(profile)?.load()?;
            show(&rule_uses_text(&RuleUses::of(&rules, read_log(Days::Last(DAYS_OF_LOG))?).list(&rules)))
        }
        Command::AiApps => {
            let apps = AiApps::new(rules).list()?;
            show(&apps.iter().map(|app| format!("{app}\n")).collect::<String>())
        }
        Command::AiChanges => show(&ai_changes_text(&AiChanges::new(rules).list()?)),
        Command::Profiles => {
            let off = profiles.is_off().then(|| "No profile is in use, so Doorman is off.\n".to_string());
            let list = profiles.list()?;
            let lines = off.into_iter().chain(list.iter().map(|profile| format!("{profile}\n")));
            show(&lines.collect::<String>())
        }
        // Only root can read their file. The firewall says what others may see of it.
        Command::Proxies => match Proxies::new(rules).list() {
            Ok(proxies) => show(&proxies_text(&proxies)),
            Err(_) => show(&Proxies::read(ACTIVITY_SOCKET).map_err(explain_if_off)?),
        },
        Command::TestProxy(name) => {
            let ProxyTest { time, is_only_for_https } =
                Proxies::test(ACTIVITY_SOCKET, &name).map_err(explain_if_off)?;
            let but = if is_only_for_https { ", but only for port 443, which https:// uses" } else { "" };
            show(&format!("The proxy {name} works{but}. It took {:.1} s.\n", time.as_secs_f64()))
        }
        Command::Schedules => {
            show(&schedule_text(&Timetable::new(&profiles.list()?, &profiles.off_times()?), Moment::now()))
        }
        Command::StreamingSites => show(&streaming_sites_text(&StreamingSites::new(rules).list()?)),
        Command::Blocklists => {
            let status = BlocklistStatus::read(ACTIVITY_SOCKET).unwrap_or_default();
            show(&blocklists_text(&lists.known()?, &own_lists.names()?, &status))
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
        Command::CheckBlocklist(list) => show_coverage(&read_list(&read_text(&list)?, &list)?),
        Command::ShowBlocklist(name) => show_coverage(&own_lists.read(&name)?),
        Command::Privacy(app) => {
            let mut contacts = contacts(&file(profile)?.load()?)?;
            contacts.retain(|contact| app.as_ref().is_none_or(|app| contact.app == app.bundle()));
            show(&contacts_csv(&contacts))
        }
        Command::Warnings => show(&warnings_text(&warnings(&file(profile)?.load()?)?)),
        Command::Dismiss(app, to) => {
            leave_out_sudo("each user has dismissed other warnings")?;
            let is_meant = |to_of_warning: Option<&Destination>| to.is_none() || to_of_warning == to.as_ref();
            let mut warnings = warnings(&file(profile)?.load()?)?;
            warnings.retain(|warning| warning.app == app.bundle() && is_meant(warning.to.as_ref()));
            if warnings.is_empty() {
                return Err(io::Error::other("there is no such warning. To see all: doorman warnings"));
            }
            warnings.iter().try_for_each(|warning| Dismissed::new(user_folder()).add(&warning.key()))
        }
        Command::Explain(app, to) => {
            let (app, to) = (app.bundle(), Destination { port: None, ..to });
            let contact =
                contacts(&file(profile)?.load()?)?.into_iter().find(|contact| contact.app == app && contact.to == to);
            match contact.and_then(|contact| contact.block) {
                Some(block) => show(&block.to_string()),
                None => show(&format!(
                    "Doorman hasn’t blocked {} at {to} in the last {DAYS_OF_LOG} days, as far as its log says.\n",
                    app.name()
                )),
            }
        }
        Command::Prompts => show(&prompts_text()),
        Command::Prompt { prompt, with_data } => {
            show(&prompt.text())?;
            let all = ["help all"].iter().chain(prompt.commands).filter(|_| with_data);
            all.into_iter().try_for_each(|command| {
                show(&format!("\n$ doorman {command}\n"))?;
                perform(Options::parse(command.split(' ').collect::<Vec<_>>()).map_err(io::Error::other)?.step, rules)
            })
        }
        Command::NewSession => Activity::begin_session(ACTIVITY_SOCKET).map_err(explain_if_off),
        Command::Data => show(&data_text(&Activity::read(ACTIVITY_SOCKET).map_err(explain_if_off)?)),
        Command::DataOfHosts => {
            let activity = Activity::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
            show(&data_of_hosts_text(&activity, Settings::load(&user_folder()).speed_unit))
        }
        Command::DataOfDays(days) => {
            show(&data_of_days_csv(&DayUse::read(ACTIVITY_SOCKET, days).map_err(explain_if_off)?))
        }
        Command::Log(request) => show_log(&request, &file(profile)?),
        Command::LogLimit => {
            let size = LogSize::read(ACTIVITY_SOCKET).ok();
            show(&LogLimit::load(rules).report(size.as_ref(), Moment::now()))
        }
        Command::About => show(&About::load(rules).to_string()),
        Command::Report { what, app, to } => {
            let facts = facts(&profiles, rules, app);
            facts.check().map_err(io::Error::other)?;
            let report = ProblemReport::new(&what, &facts);
            if let Some(way) = to {
                leave_out_sudo("the browser and the mail app are yours")?;
                return show(&sending::open(&report, way)?);
            }
            show(&report.to_string())?;
            eprintln!("\nNothing has been sent. To send it yourself, add “to github” or “to mail” to the command.");
            Ok(())
        }
        Command::Version => show(&format!("{VERSION}\n")),
        Command::Settings => show(&Settings::load(&user_folder()).to_string()),
        Command::Set(setting) => {
            leave_out_sudo("each user has settings of their own")?;
            let mut settings = Settings::load(&user_folder());
            settings.set(setting);
            settings.save(&user_folder())
        }
        Command::Reset(Reset::Settings) => {
            leave_out_sudo("each user has settings of their own")?;
            let settings = Settings::load(&user_folder());
            if settings == Settings::default() {
                return Ok(());
            }
            let state = Snapshot::of(rules, Some(settings), Moment::now())?;
            let saved = Snapshots::of_user(&user_folder()).add(&state)?;
            Reset::Settings.for_user(&user_folder())?;
            show(&how_to_go_back(&saved))
        }
        Command::Export(file) => {
            leave_out_sudo("the file is yours")?;
            profiles.list()?; // nobody could load a file with a mistake in the rules
            let state = Snapshot::of(rules, settings_for(rules), Moment::now())?;
            save_new(&file, &state.to_string())?;
            let advice = "It shows which apps and sites you use, so keep it private.";
            show(&format!("Saved in {}. {advice}\n", file.display()))
        }
        command => {
            #[cfg(windows)]
            let is_strict_mode_over = command == Command::Strict(false);
            let now = Moment::now();
            let changes = Changes { rules, now, router: &current_router, file: &read_text, settings: None };
            show(&changes.make(Step { profile, command }.real())?)?;
            #[cfg(windows)]
            if is_strict_mode_over && rules == rules_path() {
                windows::end_strict_mode()?;
            }
            Ok(())
        }
    }
}

fn show(text: &str) -> io::Result<()> {
    io::stdout().write_all(text.as_bytes())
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

/// What a report needs, as far as Doorman can find out right now.
fn facts(profiles: &Profiles, rules: &Path, app: Option<AppPath>) -> Facts {
    let state = match Activity::read(ACTIVITY_SOCKET) {
        Err(error) if error.kind() != ErrorKind::PermissionDenied => State::NotRunning,
        _ if profiles.is_off() => State::Off,
        _ => State::On,
    };
    let networks = profiles.list().unwrap_or_default().into_iter().flat_map(|profile| profile.networks);
    let connections = app.map(|app| {
        let latest = read_log(Days::Last(DAYS_OF_REPORT)).map(|log| latest_connections(&app, log));
        (app, latest)
    });
    Facts {
        about: About::load(rules),
        state,
        problems: Problems::new(problems_path()).list(),
        connections,
        own_addresses: own_addresses(),
        networks: networks.map(|network| network.name).collect(),
    }
}

/// An error for root, whose files the user couldn't change later.
fn leave_out_sudo(reason: &str) -> io::Result<()> {
    if is_other_user() { Err(io::Error::other(format!("leave out sudo, because {reason}"))) } else { Ok(()) }
}

fn show_log(LogRequest { days, filter, form }: &LogRequest, rules: &RulesFile) -> io::Result<()> {
    if filter.without_exported {
        leave_out_sudo("--new remembers for each user what they have seen")?;
    }
    let (log, rules) = (read_log(*days)?, rules.load()?);
    let countries = Countries::shipped();
    let exported = Exported::new(user_folder());
    let are_blocked = |connections: &[Connection]| {
        rules.block(connections, &listed(ACTIVITY_SOCKET, connections).unwrap_or_default())
    };
    let summaries = filter.summarize(log, countries, &exported, are_blocked);
    show(&match form {
        LogForm::Table => csv(filter, &summaries, countries),
        LogForm::ForAi => question_for_ai(filter) + &csv(filter, &summaries, countries),
        LogForm::ByCountry => countries_csv(&by_country(&summaries, countries)),
        LogForm::Groups(by) => groups_csv(&group(summaries.clone(), *by, countries, filter), *by),
    })?;
    if filter.without_exported { exported.add(&summaries) } else { Ok(()) }
}

/// Those that this user hasn't dismissed.
fn warnings(rules: &Rules) -> io::Result<Vec<Warning>> {
    Ok(Dismissed::new(user_folder()).leave_out(Warning::all(&contacts(rules)?, Moment::now().day)))
}

/// Whom the apps have contacted.
fn contacts(rules: &Rules) -> io::Result<Vec<Contact>> {
    let are_blocked = |connections: &[Connection]| {
        rules.block(connections, &listed(ACTIVITY_SOCKET, connections).unwrap_or_default())
    };
    Ok(Tallies::of(read_log(Days::Last(DAYS_OF_LOG))?).contacts(rules, are_blocked))
}

fn read_log(days: Days) -> io::Result<Log> {
    Log::read(ACTIVITY_SOCKET, days).map_err(explain_if_off)
}

/// Only for the user to read. A file that is there already stays as it is.
fn save_new(file: &Path, text: &str) -> io::Result<()> {
    create_private(file).and_then(|mut new| new.write_all(text.as_bytes())).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => {
            io::Error::other(format!("There already is a file {}. Choose another name.", file.display()))
        }
        _ => io::Error::new(error.kind(), format!("{}: {error}", file.display())),
    })
}

fn show_coverage(list: &OwnList) -> io::Result<()> {
    let log = Log::read(ACTIVITY_SOCKET, Days::Last(DAYS_OF_LOG)).ok();
    let coverage = log.map(|log| list.coverage(log));
    show(&coverage_text(list, coverage.as_ref(), DAYS_OF_LOG))
}

fn current_router() -> io::Result<Router> {
    let routers = Router::read(ACTIVITY_SOCKET).map_err(explain_if_off)?;
    routers.first().copied().ok_or_else(|| io::Error::other(format!("this {PC} isn't on a network")))
}

fn explain_if_off(error: io::Error) -> io::Error {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => io::Error::other("the firewall is off"),
        _ => error,
    }
}

#[cfg(target_os = "macos")]
use macos::{ask_administrator, own_addresses, quit, run as run_firewall, start, uninstall};
#[cfg(windows)]
use windows::{ask_administrator, own_addresses, quit, run as run_firewall, start, uninstall};

#[cfg(not(any(target_os = "macos", windows)))]
fn run_firewall(_: RulesFile) -> io::Result<()> {
    Err(io::Error::new(ErrorKind::Unsupported, "the firewall runs only on macOS and Windows"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn own_addresses() -> Vec<std::net::IpAddr> {
    Vec::new()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn quit() -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn uninstall(_: bool) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start() -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn ask_administrator(_: &str, _: &[&str]) -> io::Result<String> {
    Err(ErrorKind::Unsupported.into())
}
