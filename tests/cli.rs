//! The commands that read and change the rules file. They work on any platform.

mod private;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use doorman::{
    AiChanges, AppPath, HELP, Moment, Options, PC, Prompt, Purpose, SHORT_HELP, Snapshot, VERSION, command_line,
    is_other_user,
};
use private::{ONLY_THE_OWNER, readers};

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("doorman-cli-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        // On a Mac, that folder is behind a link. On Windows, this would only write the same path in another way.
        Self(if cfg!(windows) { path } else { path.canonicalize().unwrap() })
    }

    fn doorman(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_doorman")).arg("--rules").arg(self.rules()).args(arguments).output().unwrap()
    }

    fn rules(&self) -> PathBuf {
        self.0.join("rules")
    }
}

/// The path as the system reports it. On Windows, a folder can also have a short name, such as `RUNNER~1`.
fn real(path: &Path) -> AppPath {
    path.canonicalize().unwrap().to_str().unwrap().parse().unwrap()
}

/// The file that brings back what was there before. The command for that is ready to paste, although the path has a space.
fn copy_named_in(answer: &str) -> PathBuf {
    let (_, command) = answer.rsplit_once("What was there before is saved. To go back: doorman import ").expect(answer);
    let words = command_line::split(command).unwrap();
    assert_eq!(words.len(), 1, "{command}");
    words[0].clone().into()
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Whatever goes wrong, a password shows up nowhere.
#[test]
fn chosen_apps_use_a_proxy() {
    let folder = Folder::new("proxy");
    let works = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    let fails = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        assert!(!output.status.success(), "{arguments:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let missing =
        "doorman: there is no proxy work. Add it first, such as: doorman proxy add work socks5://127.0.0.1:1080\n";
    assert_eq!(fails(&["proxy", "use", "work", "/usr/bin/curl"]), missing);
    assert_eq!(works(&["proxies"]), "");
    works(&["proxy", "add", "work", "socks5://me:secret@127.0.0.1"]);
    works(&["proxy", "add", "home", "http://10.0.0.1:8080"]);
    assert_eq!(works(&["proxies"]), "home  http://10.0.0.1:8080\nwork  socks5://me@127.0.0.1:1080\n");
    works(&["proxy", "use", "work", "/usr/bin/curl", "country:DE"]);
    works(&["proxy", "use", "none", "*", "example.com"]);
    assert_eq!(works(&["rules"]), "proxy work /usr/bin/curl country:DE\nproxy none * site:example.com\n");
    let in_use =
        "doorman: curl still uses it in the profile Default. First: doorman proxy forget /usr/bin/curl country:DE\n";
    assert_eq!(fails(&["proxy", "remove", "work"]), in_use);
    works(&["proxy", "forget", "/usr/bin/curl", "country:DE"]);
    let nothing = "doorman: no proxy is chosen for /usr/bin/curl country:DE\n";
    assert_eq!(fails(&["proxy", "forget", "/usr/bin/curl", "country:DE"]), nothing);
    works(&["proxy", "remove", "work"]);
    assert_eq!(fails(&["proxy", "remove", "work"]), "doorman: there is no proxy work\n");

    let nobody_types = fails(&["proxy", "add", "work", "socks5://me@127.0.0.1"]);
    let advice = "Run this command in a terminal yourself, because it asks for the password then.";
    assert!(nobody_types.contains(advice), "{nobody_types}");
}

#[test]
fn adds_shows_and_removes_rules() {
    let folder = Folder::new("rules");
    assert!(folder.doorman(&["block", "/usr/bin/curl", "example.com"]).status.success());
    assert!(folder.doorman(&["allow", "/usr/bin/curl"]).status.success());
    let shown = folder.doorman(&["rules"]).stdout;
    assert_eq!(String::from_utf8(shown).unwrap(), "block /usr/bin/curl example.com\nallow /usr/bin/curl *\n");
    assert!(folder.doorman(&["remove", "/usr/bin/curl"]).status.success());
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "block /usr/bin/curl example.com\n");
}

/// Otherwise the rule that still counts would be lost.
#[test]
fn a_rule_that_is_over_already_changes_nothing() {
    let folder = Folder::new("over");
    let rule = "allow /usr/bin/curl a.org until 2126-12-24 10:00\n";
    fs::write(folder.rules(), rule).unwrap();
    for command in [
        "allow /usr/bin/curl a.org until 2020-01-01 10:00",
        "allow /usr/bin/curl a.org until 2126-02-30 10:00",
        "limit Default 1 GB until 2020-01-01 10:00",
        "do 'block /usr/bin/curl' 'block /usr/bin/curl until 2020-01-01 10:00'",
    ] {
        let words = command_line::split(command).unwrap();
        let output = folder.doorman(&words.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(!output.status.success(), "{command}");
        assert_eq!(fs::read_to_string(folder.rules()).unwrap(), rule, "{command}");
    }
}

/// Older versions let them through.
#[test]
fn lines_with_a_time_that_never_comes_still_load() {
    let folder = Folder::new("old-times");
    let lines = "\
allow /usr/bin/curl a.org until 2020-01-01 10:00
allow /usr/bin/curl b.org until 2026-02-30 10:00
use 2026-02-30 18:00 to 2126-02-31 08:00
limit 1 GB from 2020-01-01 09:00 until 2020-02-30 10:00
";
    fs::write(folder.rules(), lines).unwrap();
    assert_eq!(String::from_utf8(folder.doorman(&["rules"]).stdout).unwrap(), lines);
    for command in [
        "remove allow /usr/bin/curl a.org until 2020-01-01 10:00",
        "remove allow /usr/bin/curl b.org until 2026-02-30 10:00",
        "unschedule Default 2026-02-30 18:00 to 2126-02-31 08:00",
        "limit Default none",
    ] {
        let output = folder.doorman(&command.split(' ').collect::<Vec<_>>());
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
    }
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "");
}

/// They never apply, but the others in the same file do.
#[test]
fn lines_with_a_place_that_cannot_exist_still_load() {
    let folder = Folder::new("old-places");
    let lines = "\
block /usr/bin/curl 300.1.1.1
block /usr/bin/curl example.com:0
block /usr/bin/curl -example-.com
slow * nosite to 1 Mbit/s
pause * 300.1.1.1 above 5 Mbit/s over 5 s for 1 h
";
    fs::write(folder.rules(), lines).unwrap();
    assert_eq!(String::from_utf8(folder.doorman(&["rules"]).stdout).unwrap(), lines);
    for command in [
        "remove /usr/bin/curl 300.1.1.1",
        "remove /usr/bin/curl example.com:0",
        "remove block /usr/bin/curl -example-.com",
        "slow * Nosite never",
        "pause * 300.1.1.1 never",
    ] {
        let output = folder.doorman(&command.split(' ').collect::<Vec<_>>());
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
    }
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "");
}

#[test]
fn midnight_is_the_end_of_a_day() {
    let folder = Folder::new("midnight");
    let doorman = |command: &str| {
        let output = folder.doorman(&command.split(' ').collect::<Vec<_>>());
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    fs::write(folder.rules(), "allow * *\nuse sat 00:00-00:00\nuse sun 10:00-10:00\n").unwrap(); // as older versions did
    assert!(doorman("schedule").contains(" Default: sat 00:00-24:00\n"));
    doorman("unschedule Default sun 10:00-10:00");
    doorman("schedule Default sat 00:00-24:00");
    assert_eq!(doorman("rules"), "allow * *\nuse sat 00:00-24:00\n", "it is there already");
    doorman("unschedule Default sat 00:00-00:00");
    doorman("schedule Default 2126-12-24 18:00-24:00");
    let shown = "  Default: 2126-12-24 18:00 to 2126-12-24 24:00\nNext: 2126-12-24 18:00, Default\n";
    assert_eq!(doorman("schedule"), shown);
    assert_eq!(doorman("profiles"), "* Default (block-list, 2126-12-24 18:00 to 2126-12-24 24:00)\n");
    doorman("unschedule Default 2126-12-24 18:00 to 2126-12-24 24:00");
    assert_eq!(doorman("rules"), "allow * *\n");
}

#[test]
fn says_which_part_of_a_web_address_it_uses() {
    let folder = Folder::new("web-address");
    let output = folder.doorman(&["block", "/usr", "https://www.example.org/page"]);
    let expected = "This is for www.example.org, the host in the web address.\n";
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "block /usr www.example.org\n");
    let output = folder.doorman(&["block", "/usr", "https://a.org/x", "until", "2020-01-01", "10:00"]);
    assert!(output.stdout.is_empty() && !output.status.success(), "only if it works");
}

/// Someone may want to install it later, or has mistyped its path.
#[test]
fn says_that_no_app_is_there_yet() {
    let folder = Folder::new("missing-app");
    let said = |command: &str| {
        let words = command_line::split(command).unwrap();
        let output = folder.doorman(&words.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    let note = "There is no app at /Applications/Nope.app yet, so check the path.\n";
    for command in [
        "block /Applications/Nope.app",
        "allow /Applications/Nope.app example.com",
        "slow /Applications/Nope.app a.com b.com to 1 Mbit/s",
        "do 'block /Applications/Nope.app a.com' 'block /Applications/Nope.app b.com' 'block /usr'",
    ] {
        assert_eq!(said(command), note, "{command}");
    }
    for command in ["block '*' a.com", "block '/Applications/Nope*' a.com", "slow '*' a.com to 1 Mbit/s", "block /usr"]
    {
        assert_eq!(said(command), "", "{command}");
    }
    assert_eq!(said("remove /Applications/Nope.app"), "", "that is over");
    assert!(said("rules").contains("allow /Applications/Nope.app example.com\n"), "it works all the same");
}

#[test]
fn says_which_version_it_is() {
    let folder = Folder::new("version");
    let text = |arguments: &[&str]| String::from_utf8(folder.doorman(arguments).stdout).unwrap();
    assert_eq!(text(&["version"]), format!("{VERSION}\n"));
    fs::write(folder.0.join("rules.installed"), "2026-12-22 23:10:05 0.7.3\n").unwrap();
    let about = text(&["about"]);
    assert!(about.starts_with(&format!("Doorman {VERSION}\nInstalled: 2026-12-22 23:10\nThis {PC}: ")), "{about}");
}

/// It only shows it. Someone has to say how to send it, and does that themselves then.
#[test]
fn a_report_says_what_went_wrong() {
    let folder = Folder::new("report");
    folder.doorman(&["add-network", "Default", "Hotel Zur Post", "a4:91:b1:00:11:22"]);
    let output = folder.doorman(&["report", "/Users/anna/Chat.app is offline at Hotel Zur Post."]);
    let [text, note] = [output.stdout, output.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    let start = format!("~/Chat.app is offline at [network].\n\n    Doorman {VERSION} is");
    assert!(output.status.success() && text.starts_with(&start), "{text}");
    assert!(text.contains("\nLatest errors of the firewall") && !text.contains("Latest connections"), "{text}");
    assert!(note.contains("Nothing has been sent"), "{note}");
    let output = folder.doorman(&["report", "My chat is offline.", "for", "/Applications/Chat.app"]);
    assert!(String::from_utf8(output.stdout).unwrap().contains("\nLatest connections of Chat"));
}

#[test]
fn says_when_there_is_nothing_to_remove() {
    let output = Folder::new("nothing").doorman(&["remove", "/usr/bin/curl"]);
    assert!(!output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "doorman: there is no rule for /usr/bin/curl *\n");
}

/// An AI that can use Terminal reads the data itself.
#[test]
fn shows_ready_questions_for_an_ai() {
    let folder = Folder::new("prompts");
    let shown = |arguments: &[&str]| String::from_utf8(folder.doorman(arguments).stdout).unwrap();
    for Prompt { name, title, .. } in Prompt::ALL {
        assert!(shown(&["prompts"]).contains(&format!("{name:8} {title}")), "{}", shown(&["prompts"]));
    }
    let [blocked, ..] = Prompt::ALL;
    assert_eq!(shown(&["prompt", "blocked"]), blocked.text());
    let with_data = shown(&["prompt", "blocked", "--with-data"]);
    let expected = format!("{}\n$ doorman help all\n{}\n$ doorman log 30 --only-blocked\n", blocked.text(), *HELP);
    assert_eq!(with_data, expected, "it stops there, because no firewall runs");
}

/// Everything that Doorman keeps next to the rules. The firewall finds rules there all the time.
#[test]
fn goes_back_to_how_it_was_on_the_first_day() {
    let folder = Folder::new("reset");
    let list = folder.0.join("list.txt");
    fs::write(&list, "ads.example.com\n").unwrap();
    let doorman = |command: &str| {
        let output = folder.doorman(&command.split(' ').collect::<Vec<_>>());
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
    };
    let files = || {
        let names = fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name != "list.txt").collect::<BTreeSet<_>>()
    };
    fs::write(folder.rules(), "").unwrap();
    for command in [
        "block /usr/bin/curl",
        "add-profile Travel ask",
        "profile Travel",
        "add-blocklist Gambling",
        &format!("import-blocklist Mine {}", list.display()),
        "remove-streaming-site YouTube",
        "add-ai-app /usr/bin/curl",
        "keep-log 7 days",
        "proxy add work socks5://127.0.0.1:1080",
        "off",
    ] {
        doorman(command);
    }
    AiChanges::new(folder.rules())
        .make(Options::parse(["block", "/usr/bin/curl", "a.com"]).unwrap().step, "claude", Moment::now())
        .unwrap();
    assert_eq!(files().len(), 10, "each kind of file: {:?}", files());
    let backup = folder.0.join("rules.backup");
    fs::write(&backup, "mine").unwrap();

    doorman("reset rules");
    let expected = ["rules", "rules.backup", "rules.saved"].map(String::from);
    assert_eq!(files(), expected.into(), "nobody else's files, and what was there before");
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), include_str!("../Resources/doorman.rules"));
    assert!(!fs::symlink_metadata(folder.rules()).unwrap().is_symlink());
    doorman("rules"); // they have no mistake
}

/// Each step says what it does, for people and for AIs.
#[test]
fn saves_the_state_and_loads_it_again() {
    let folder = Folder::new("state");
    fs::write(folder.rules(), "allow * *\nblock /usr/bin/env a.com\n").unwrap();
    let run = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    let file = folder.0.join("state.txt");
    let path = file.to_str().unwrap();
    let (is_saved, answer) = run(&["export", path]);
    if is_other_user() {
        assert_eq!((is_saved, answer.contains("leave out sudo")), (false, true), "{answer}");
        let state = Snapshot::of(&folder.rules(), None, Moment::now()).unwrap();
        fs::write(&file, state.to_string()).unwrap();
    } else {
        assert_eq!(answer, format!("Saved in {path}. It shows which apps and sites you use, so keep it private.\n"));
        assert_eq!(readers(&file), ONLY_THE_OWNER);
        let taken = format!("doorman: There already is a file {path}. Choose another name.\n");
        assert_eq!(run(&["export", path]), (false, taken));
        fs::write(folder.rules(), "alow * *\n").unwrap();
        let (is_saved, answer) = run(&["export", &format!("{path}.new")]);
        assert!(!is_saved && answer.contains("line 1: expected"), "nobody could load it: {answer}");
    }

    fs::write(folder.rules(), "allow * *\n").unwrap();
    let (is_loaded, answer) = run(&["import", path]);
    let changes =
        format!("Loading {path} changes this:\n1. block env (/usr/bin/env) at a.com, in the profile “Default”\n\nWhat");
    assert!(is_loaded && answer.starts_with(&changes), "{answer}");
    let copy = copy_named_in(&answer);
    assert_eq!(copy.parent(), Some(&*folder.0.join("rules.saved")));
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "allow * *\nblock /usr/bin/env a.com\n");
    let nothing = "doorman: Doorman is already set up like this, so there is nothing to load.\n";
    assert_eq!(run(&["import", path]), (false, nothing.to_string()));
    let missing = folder.0.join("nothing.txt").display().to_string();
    assert!(run(&["import", &missing]).1.starts_with(&format!("doorman: {missing}: ")));

    assert!(run(&["import", copy.to_str().unwrap()]).0);
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "allow * *\n");
}

/// Homebrew's commands are links, and the system reports the program they lead to.
#[test]
fn a_rule_for_a_link_applies_to_the_program_behind_it() {
    let folder = Folder::new("link");
    let (program, link) = (folder.0.join("program"), folder.0.join("link"));
    fs::write(&program, "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&program, &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&program, &link).unwrap();
    assert!(folder.doorman(&["block", link.to_str().unwrap()]).status.success());
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), format!("block {} *\n", real(&program)));
}

/// Programs from the Store have a stand-in for each user, with a name that is easy to type. Windows 11 comes with some of them.
#[cfg(windows)]
#[test]
fn a_rule_for_a_stand_in_applies_to_the_program_from_the_store() {
    let folder = Folder::new("stand-in");
    let stand_ins = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"Microsoft\WindowsApps");
    let programs = fs::read_dir(stand_ins).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut programs = programs.filter(|path| path.extension().is_some_and(|it| it == "exe"));
    let Some(stand_in) = programs.next() else { return eprintln!("there is none on this PC") };
    assert!(folder.doorman(&["block", stand_in.to_str().unwrap()]).status.success());
    let rule = fs::read_to_string(folder.rules()).unwrap();
    let program = rule.trim_end().trim_start_matches("block ").trim_end_matches(" *");
    let is_elsewhere = !program.to_lowercase().contains(r"\appdata\local\");
    assert!(is_elsewhere && Path::new(program).exists(), "{}: {rule}", stand_in.display());
}

/// Many apps have a folder for each version there, and the rule is for all of them.
#[cfg(windows)]
#[test]
fn an_app_can_be_there_in_any_version() {
    let folder = Folder::new("version");
    fs::create_dir(folder.0.join("app-1.0.9175")).unwrap();
    fs::write(folder.0.join("app-1.0.9175").join("Chat.exe"), "").unwrap();
    let block = |program: &str| {
        let output = folder.doorman(&["block", folder.0.join(program).to_str().unwrap()]);
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(block("Chat.exe"), "");
    assert!(block("Other.exe").starts_with("There is no app at "));
}

#[test]
fn the_log_can_be_limited() {
    let folder = Folder::new("keep-log");
    let doorman = |arguments: &[&str]| String::from_utf8(folder.doorman(arguments).stdout).unwrap();
    let off = "The firewall is off, so nobody can say how large the log is.\n";
    let time =
        |text: &str| format!("Connections are deleted after {text}.\n{off}The log never gets larger than 10 GB.\n");
    assert_eq!(doorman(&["keep-log"]), time("30 days"), "at first");
    doorman(&["keep-log", "7", "days"]);
    assert_eq!(doorman(&["keep-log"]), time("7 days"));
    doorman(&["keep-log", "50", "GB"]);
    let expected = format!("The oldest connections are deleted once the log is larger than 50 GB.\n{off}");
    assert_eq!(doorman(&["keep-log"]), expected, "the latest choice counts alone");
}

/// Whatever is wrong with a list, nobody may be stuck with it.
#[test]
fn every_list_can_be_deleted() {
    let folder = Folder::new("delete-list");
    let (file, lists) = (folder.0.join("ads.txt"), folder.0.join("rules.lists"));
    let in_use = || fs::read_to_string(folder.0.join("rules.blocklists")).unwrap();
    let delete = |list: &str| folder.doorman(&["delete-blocklist", list]).status.success();
    fs::write(&file, "ads.example\n").unwrap();
    for list in ["Damaged", "Gone"] {
        assert!(folder.doorman(&["import-blocklist", list, file.to_str().unwrap()]).status.success());
    }
    fs::write(lists.join("Damaged.txt"), b"\xff\xfe\0broken").unwrap();
    fs::remove_file(lists.join("Gone.txt")).unwrap();
    assert!(delete("Damaged") && delete("Gone"));
    assert_eq!((in_use().as_str(), fs::read_dir(&lists).unwrap().count()), ("", 0));
    assert!(!delete("Damaged"), "it is gone");

    let address = "https://example.com/my-list.txt";
    let shown = || String::from_utf8(folder.doorman(&["blocklists"]).stdout).unwrap();
    assert!(folder.doorman(&["add-blocklist", address]).status.success() && shown().contains(&format!("* {address}")));
    assert!(folder.doorman(&["remove-blocklist", address]).status.success());
    assert!(shown().contains(&format!("  {address}\n")), "it is off, but stays: {}", shown());
    assert!(delete(address) && !shown().contains(address) && in_use().is_empty());
    assert!(folder.doorman(&["add-blocklist", address]).status.success() && delete(address), "also while it is in use");
    assert!(!delete(address));
}

/// They are files of the user, whom nobody but the user should shut out.
#[test]
fn the_settings_belong_to_whoever_runs_the_command() {
    let folder = Folder::new("settings");
    let doorman = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_doorman"));
        // Windows has another name for it.
        let output = command.env("HOME", &folder.0).env("USERPROFILE", &folder.0).args(arguments).output().unwrap();
        String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
    };
    assert_eq!(
        doorman(&["settings"]),
        "speeds Mbit/s\nmenu-data today\nmode simple\npin off\ntheme system\nwarnings list\n"
    );
    let answer = doorman(&["set", "speeds", "MB/s"]);
    if is_other_user() {
        assert!(answer.contains("leave out sudo"), "{answer}");
    } else {
        assert_eq!(
            (answer.as_str(), doorman(&["settings"]).as_str()),
            ("", "speeds MB/s\nmenu-data today\nmode simple\npin off\ntheme system\nwarnings list\n")
        );
        let answer = doorman(&["reset", "settings"]);
        let place = if cfg!(windows) { r"AppData\Local" } else { "Library/Application Support" };
        let saved = folder.0.join(place).join("Doorman").join("saved");
        assert_eq!(copy_named_in(&answer).parent(), Some(&*saved));
        assert_eq!(doorman(&["reset", "settings"]), "", "nothing is left to reset");
        assert_eq!(fs::read_dir(saved).unwrap().count(), 1);
    }
}

#[test]
fn adds_uses_and_removes_profiles() {
    let folder = Folder::new("profiles");
    let doorman = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    doorman(&["allow", "*"]);
    doorman(&["add-profile", "Travel", "allow-list"]);
    doorman(&["profile", "Travel"]);
    doorman(&["allow", "/usr/bin/curl"]);
    assert_eq!(doorman(&["profiles"]), "  Default (block-list)\n* Travel (allow-list)\n");
    assert!(doorman(&["rules"]).ends_with("allow /usr/bin/curl *\n"));
    doorman(&["profile", "Default"]);
    assert_eq!(doorman(&["rules"]), "allow * *\n");
    assert!(doorman(&["schedule"]).starts_with("There are no times yet."));
    doorman(&["schedule", "off", "2126-12-24", "10:00-11:00"]);
    assert_eq!(doorman(&["schedule"]), "  Off: 2126-12-24 10:00 to 2126-12-24 11:00\nNext: 2126-12-24 10:00, Off\n");
    doorman(&["schedule", "Off", "never"]);
    doorman(&["schedule", "Travel", "sat-sun", "08:00-20:00"]);
    doorman(&["schedule", "Travel", "2126-12-24", "18:00", "to", "2126-12-27", "08:00"]);
    let times = "sat sun 08:00-20:00, 2126-12-24 18:00 to 2126-12-27 08:00";
    assert_eq!(doorman(&["profiles"]), format!("* Default (block-list)\n  Travel (allow-list, {times})\n"));
    assert!(doorman(&["schedule"]).contains(" Travel: 2126-12-24 18:00 to 2126-12-27 08:00\nNext: "));
    doorman(&["unschedule", "Travel", "sat-sun", "08:00-20:00"]);
    assert!(!folder.doorman(&["unschedule", "Travel", "sat-sun", "08:00-20:00"]).status.success(), "it is gone");
    let past = folder.doorman(&["schedule", "Travel", "2026-01-01", "08:00-09:00"]);
    assert!(String::from_utf8_lossy(&past.stderr).contains("That time is over already"));
    doorman(&["schedule", "Travel", "never"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list)\n");
    doorman(&["slow", "*", "*.googlevideo.com", "to", "1.1", "Mbit/s"]);
    assert_eq!(doorman(&["rules"]), "allow * *\nslow * *.googlevideo.com to 1.1 Mbit/s\n");
    doorman(&["slow", "*", "*.googlevideo.com", "never"]);
    assert_eq!(doorman(&["rules"]), "allow * *\n");
    assert!(!folder.doorman(&["slow", "*", "*.googlevideo.com", "never"]).status.success());
    doorman(&["pause", "*", "*.a.com", "above", "5", "Mbit/s", "over", "30", "s", "for", "1", "h"]);
    assert_eq!(doorman(&["rules"]), "allow * *\npause * *.a.com above 5 Mbit/s over 30 s for 1 h\n");
    doorman(&["pause", "*", "*.a.com", "never"]);
    assert_eq!(doorman(&["rules"]), "allow * *\n");
    assert!(!folder.doorman(&["pause", "*", "*.a.com", "never"]).status.success());
    doorman(&["limit", "Travel", "500", "MB", "a", "day"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list, 500 MB a day)\n");
    doorman(&["limit", "Travel", "none"]);
    let nothing = folder.doorman(&["limit", "Travel", "example.com", "none"]);
    assert_eq!(String::from_utf8(nothing.stderr).unwrap(), "doorman: Travel has no limit for example.com\n");
    // The log has the path of the program, whose data counts for the app.
    let helper = "/Applications/My Chat.app/Contents/Helpers/Media";
    for app in [helper, "/Applications/Adobe*"] {
        doorman(&["limit", "Travel", app, "1", "GB", "a", "day"]);
    }
    let apps: Vec<String> = doorman(&["rules", "--profile", "Travel"])
        .lines()
        .filter(|line| line.starts_with("limit"))
        .map(|line| line.split_once(" * ").unwrap().0.to_string())
        .collect();
    assert_eq!(apps, ["limit /Applications/My Chat.app", "limit /Applications/Adobe*"]);
    for app in [helper, "/Applications/Adobe*"] {
        doorman(&["limit", "Travel", app, "none"]);
    }
    doorman(&["add-network", "Travel", "Hotel Zur Post", "a4:91:b1:00:11:22"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list, on Hotel Zur Post)\n");
    let moved = doorman(&["add-network", "Default", "Hotel", "a4:91:b1:00:11:22"]);
    assert_eq!(moved, "This network has moved from the profile Travel to Default.\n");
    assert_eq!(doorman(&["profiles"]), "* Default (block-list, on Hotel)\n  Travel (allow-list)\n");
    doorman(&["add-network", "Travel", "Hotel Zur Post", "a4:91:b1:00:11:22"]);
    doorman(&["remove-network", "Travel", "Hotel Zur Post"]);
    assert!(!folder.doorman(&["remove-network", "Travel", "Hotel Zur Post"]).status.success());
    assert!(!folder.doorman(&["schedule", "Nowhere", "daily", "08:00-20:00"]).status.success());
    doorman(&["remove-profile", "Travel"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n");
}

#[test]
fn imports_uses_and_deletes_a_list() {
    let folder = Folder::new("import");
    let file = folder.0.join("answer.txt");
    fs::write(&file, "ads.com  # ads\nhttps://example.com/ads\n203.0.113.*\n").unwrap();
    let output = folder.doorman(&["import-blocklist", "My ads", file.to_str().unwrap()]);
    let expected = "\
My ads: 2 entries
Line 2 can't be used: https://example.com/ads
  HTTPS hides everything after the host. To block the whole site, write example.com.
";
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    let list = folder.0.join("rules.lists/My ads.txt");
    assert_eq!(fs::read_to_string(&list).unwrap(), "# Name: My ads\nads.com  # ads\n203.0.113.*\n");
    let in_use = || fs::read_to_string(folder.0.join("rules.blocklists")).unwrap();
    assert_eq!(in_use(), "My ads\n");

    assert!(folder.doorman(&["remove-from-blocklist", "My ads", "ads.com"]).status.success());
    assert_eq!(fs::read_to_string(&list).unwrap(), "# Name: My ads\n203.0.113.*\n");
    for (entry, mistake) in [("ads.com", "ads.com isn't on the list My ads"), ("203.0.113.*", "it is the last entry")] {
        let output = folder.doorman(&["remove-from-blocklist", "My ads", entry]);
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success() && text.contains(mistake), "{text}");
    }

    assert!(folder.doorman(&["remove-blocklist", "My ads"]).status.success() && in_use().is_empty() && list.exists());
    assert!(folder.doorman(&["add-blocklist", "My ads"]).status.success() && in_use() == "My ads\n");
    assert!(folder.doorman(&["delete-blocklist", "My ads"]).status.success() && in_use().is_empty() && !list.exists());
    let again = folder.doorman(&["add-blocklist", "My ads"]);
    assert_eq!(String::from_utf8(again.stderr).unwrap(), "doorman: there is no list My ads\n");
    fs::write(&file, "Sorry, I can't help with that.\n").unwrap();
    assert!(!folder.doorman(&["import-blocklist", "My ads", file.to_str().unwrap()]).status.success());
    assert!(!list.exists());
}

#[test]
fn says_which_argument_is_wrong() {
    let output = Folder::new("wrong").doorman(&["allow", "curl"]);
    assert!(!output.status.success());
    let mistake = String::from_utf8(output.stderr).unwrap();
    assert!(mistake.starts_with("doorman: “curl” isn’t an app. Write its full path"), "{mistake}");
}

#[test]
fn explains_what_people_need_and_everything() {
    let help = |arguments: &[&str]| Folder::new("help").doorman(arguments).stdout;
    assert_eq!((help(&[]), help(&["help"])), (SHORT_HELP.as_bytes().into(), SHORT_HELP.as_bytes().into()));
    assert_eq!(help(&["help", "all"]), HELP.as_bytes());
}

#[test]
fn no_profile_means_that_doorman_is_off() {
    let folder = Folder::new("off");
    let doorman = |words: &[&str]| {
        let output = folder.doorman(words);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    doorman(&["allow", "*"]);
    assert_eq!(doorman(&["off"]), "");
    let profiles = "No profile is in use, so Doorman is off.\n  Default (block-list)\n";
    assert_eq!(doorman(&["profiles"]), profiles);
    doorman(&["on"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n");
}

/// Whatever the window can do. It uses these commands itself.
#[test]
fn sets_up_another_profile_in_one_go() {
    let folder = Folder::new("do");
    let doorman = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    doorman(&["allow", "*"]);
    let app = folder.0.join("Web Browser.app");
    fs::create_dir(&app).unwrap();
    let steps = [
        "add-profile Travel ask",
        "kind Travel allow-list",
        &format!("allow {app:?} --profile Travel"),
        "--profile Travel slow * YouTube to 1.1 Mbit/s",
        "limit Travel 500 MB a day",
    ];
    assert_eq!(doorman(&[&["do"][..], &steps].concat()), (true, String::new()));
    let (_, travel) = doorman(&["--profile", "Travel", "rules"]);
    let expected = format!(
        "\
block * *
allow {} *
slow * *.googlevideo.com to 1.1 Mbit/s
limit 500 MB a day",
        real(&app)
    );
    let (rules, start) = travel.rsplit_once(" from ").unwrap();
    assert!(rules.ends_with(&expected) && start.trim().parse::<Moment>().is_ok(), "{travel}");
    assert_eq!(doorman(&["rules"]), (true, "allow * *\n".to_string()), "the profile in use stays as it is");
    doorman(&["slow", "*", "youtube", "never", "--profile", "Travel"]);
    assert!(!doorman(&["rules", "--profile", "Travel"]).1.contains("slow"));

    let mistake = "doorman: step 2: there is no profile Nowhere\nThe steps before it are done.\n";
    assert_eq!(doorman(&["do", "block /opt/tool", "profile Nowhere", "profile Travel"]), (false, mistake.to_string()));
    assert_eq!(doorman(&["rules"]).1, "allow * *\nblock /opt/tool *\n");
    let (is_done, mistake) = doorman(&["do", "block /usr/bin/curl", "profil Travel"]);
    assert!(!is_done && mistake.starts_with("doorman: profil Travel: There is no command “profil”."), "{mistake}");
    assert!(!doorman(&["rules"]).1.contains("curl"), "it reads all steps before the first one");
}

#[test]
fn shows_all_lists_with_a_star_at_those_in_use() {
    let folder = Folder::new("lists");
    let doorman = |arguments: &[&str]| String::from_utf8(folder.doorman(arguments).stdout).unwrap();
    let file = folder.0.join("answer.txt");
    fs::write(&file, "ads.com  # ads\nhttps://example.com/ads\n").unwrap();
    for name in ["Mine", "Old"] {
        doorman(&["import-blocklist", name, file.to_str().unwrap()]);
    }
    doorman(&["remove-blocklist", "Old"]);
    let lists = doorman(&["blocklists"]);
    assert!(lists.starts_with("  Ads, trackers and malware\n    hBlock  https://hblock."), "{lists}");
    assert!(lists.ends_with("\n* Mine\n  Old\n"), "{lists}");
    doorman(&["add-blocklist", "gambling"]);
    let [usual, other] = [true, false]
        .map(|is_usual| Purpose::Gambling.lists().iter().find(|list| list.is_usual == is_usual).unwrap().address);
    let lists = doorman(&["blocklists"]);
    assert!(lists.contains("\n* Gambling\n  * ") && lists.contains(&format!("  {usual}\n")), "{lists}");
    doorman(&["add-blocklist", other]);
    doorman(&["remove-blocklist", usual]);
    let lines = doorman(&["blocklists"]);
    let is_in_use = |address| lines.lines().find(|line| line.contains(address)).unwrap().starts_with("  * ");
    assert!(is_in_use(other) && !is_in_use(usual), "{lines}");
    assert!(doorman(&["blocklist-format"]).contains("doubleclick.net"));
    for list in [doorman(&["check-blocklist", file.to_str().unwrap()]), doorman(&["show-blocklist", "Mine"])] {
        assert!(list.starts_with("Doorman is off, so it can't say what this would have blocked.\n"), "{list}");
    }
}

#[test]
fn the_streaming_sites_can_change() {
    let folder = Folder::new("streaming");
    let doorman = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    doorman(&["allow", "*"]);
    assert!(doorman(&["slow", "streaming", "to", "1.1", "Mbit/s"]).0);
    assert_eq!(doorman(&["rules"]).1, "allow * *\nslow streaming to 1.1 Mbit/s\n");
    assert!(doorman(&["add-streaming-site", "Facebook", "https://scontent.xx.fbcdn.net/v/t42.mp4"]).0);
    assert!(doorman(&["remove-streaming-site", "YouTube"]).0);
    let (_, list) = doorman(&["streaming-sites"]);
    let expected = "\
YouTube
  off  *.googlevideo.com
Facebook
  on   video*.fbcdn.net
  on   *.scontent.xx.fbcdn.net  (added)
Instagram
";
    assert!(list.starts_with(expected), "{list}");
    let problem = "doorman: YouTube isn't slowed down\n";
    assert_eq!(doorman(&["remove-streaming-site", "YouTube"]), (false, problem.to_string()));
    assert!(doorman(&["delete-streaming-site", "Facebook", "scontent.xx.fbcdn.net"]).0);
    let problem = "doorman: nobody has added *.nflxvideo.net to Netflix\n";
    assert_eq!(doorman(&["delete-streaming-site", "Netflix", "*.nflxvideo.net"]), (false, problem.to_string()));
    assert!(doorman(&["reset-streaming-sites"]).0);
    let (_, list) = doorman(&["streaming-sites"]);
    assert!(!list.contains("  off ") && !list.contains("(added)"), "{list}");
    assert!(doorman(&["slow", "streaming", "never"]).0);
    assert_eq!(doorman(&["rules"]).1, "allow * *\n");
}

#[test]
fn shows_and_takes_back_what_an_ai_has_changed() {
    let folder = Folder::new("ai");
    let doorman = |arguments: &[&str]| {
        let output = folder.doorman(arguments);
        (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    doorman(&["allow", "*"]);
    assert!(doorman(&["ai-apps"]).1.is_empty() && doorman(&["ai-changes"]).1.is_empty());
    let whatsapp = "/Applications/WhatsApp.app";
    assert!(doorman(&["add-ai-app", whatsapp]).0);
    assert_eq!(doorman(&["ai-apps"]).1, format!("{whatsapp}\n"));
    let problem = "doorman: there is nothing to take back\n";
    assert_eq!(doorman(&["undo"]), (false, problem.to_string()));
    let changes = AiChanges::new(folder.0.join("rules"));
    let words = ["slow", "/Applications/WhatsApp.app", "*.whatsapp.net", "to", "1.1", "Mbit/s"].map(str::to_string);
    let step = Options::parse(&words).unwrap().step;
    changes.make(step, "/opt/claude", "2026-12-22 14:05:00".parse().unwrap()).unwrap();
    let line =
        "2026-12-22 14:05:00  slow /Applications/WhatsApp.app *.whatsapp.net to 1.1 Mbit/s  (Default, by claude)\n";
    assert_eq!(doorman(&["ai-changes"]).1, line);
    assert_eq!(doorman(&["undo", "all"]), (true, "Taken back: 1 change\n".to_string()));
    assert_eq!(doorman(&["rules"]).1, "allow * *\n");
    assert!(doorman(&["remove-ai-app", whatsapp]).0 && !doorman(&["remove-ai-app", whatsapp]).0);
}
