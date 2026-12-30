//! How Doorman names the apps of a Windows PC. A path says itself where it is from, so every system can test this.

use std::collections::HashSet;

use doorman::{Action, App, AppPath, Command, Connection, Options, OwnList, Rule, how_to_go_back, short_names};

const FIREFOX: &str = r"C:\Program Files\Mozilla Firefox\firefox.exe";

fn app(path: &str) -> AppPath {
    path.parse().unwrap_or_else(|_| panic!("{path}"))
}

fn blocks(rule: &str, program: &str) -> bool {
    let rule: Rule = format!("block {rule} *").parse().unwrap_or_else(|_| panic!("{rule}"));
    rule.matches(&Connection {
        app: app(program),
        host: None,
        address: "203.0.113.7:443".parse().unwrap(),
        is_call: false,
    })
}

#[test]
fn an_app_is_a_full_path() {
    for (typed, path) in [
        (FIREFOX, FIREFOX),
        ("c:/Windows/System32/curl.exe", r"C:\Windows\System32\curl.exe"),
        (r"C:\Program Files\\Mozilla Firefox\", r"C:\Program Files\Mozilla Firefox"),
        (r"\\server\share\tools\app.exe", r"\\server\share\tools\app.exe"),
        // As Windows' own functions write long paths.
        (r"\\?\C:\Tools\app.exe", r"C:\Tools\app.exe"),
        (r"\\?\UNC\server\share\app.exe", r"\\server\share\app.exe"),
    ] {
        assert_eq!(app(typed).as_str(), path);
    }
    for text in [
        "firefox.exe",
        r"Mozilla Firefox\firefox.exe",
        r"\Windows\System32\curl.exe",
        "C:firefox.exe",
        r"C:\",
        r"\\server\share",
        r"\\?\",
        r"1:\app.exe",
        r"C:\a|b.exe",
        "C:\\a\"b.exe",
        r"C:\D:\app.exe",
        "C:\\app.exe\nallow * *",
    ] {
        assert!(text.parse::<AppPath>().is_err(), "{text}");
    }
}

#[test]
fn upper_and_lower_case_are_the_same() {
    let (one, other) = (app(FIREFOX), app(&FIREFOX.to_uppercase()));
    assert_eq!(one, other);
    assert_eq!(HashSet::from([one, other]).len(), 1);
    assert!(blocks(r"c:\program files\mozilla firefox\FIREFOX.EXE", FIREFOX));
    assert!(blocks(r"C:\PROGRAM FILES", FIREFOX));
    assert_ne!(app("/Applications/Mail.app"), app("/applications/mail.app"), "a Mac's path stays as it is");
}

#[test]
fn an_app_goes_by_the_name_of_its_program() {
    for (path, name) in [
        (FIREFOX, "firefox"),
        (r"C:\Program Files\Microsoft Office\root\Office16\OUTLOOK.EXE", "OUTLOOK"),
        (r"C:\Program Files\Adobe", "Adobe"),
        (r"C:\Tools\node", "node"),
    ] {
        assert_eq!((app(path).bundle().as_str(), app(path).name()), (path, name));
    }
}

/// Many apps put each version into a folder of its own. A rule for one of them would end with the next update.
#[test]
fn an_update_changes_no_app() {
    for (program, updated, bundle, name) in [
        (
            r"C:\Users\Ada\AppData\Local\Discord\app-1.0.9175\Discord.exe",
            r"C:\Users\Ada\AppData\Local\Discord\app-1.0.9180\Discord.exe",
            r"C:\Users\Ada\AppData\Local\Discord\Discord.exe",
            "Discord",
        ),
        (
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\131.0.2903.112\msedgewebview2.exe",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\143.0.3650.80\msedgewebview2.exe",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe",
            "msedgewebview2",
        ),
        (
            r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.24090.11-0\MsMpEng.exe",
            r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.25010.5-0\MsMpEng.exe",
            r"C:\ProgramData\Microsoft\Windows Defender\Platform\MsMpEng.exe",
            "MsMpEng",
        ),
        (
            r"C:\Users\Ada\AppData\Roaming\nvm\v20.10.0\node.exe",
            r"C:\Users\Ada\AppData\Roaming\nvm\v22.1.0\node.exe",
            r"C:\Users\Ada\AppData\Roaming\nvm\node.exe",
            "node",
        ),
        (
            r"C:\Users\Ada\.local\share\claude\versions\2.1.355.exe",
            r"C:\Users\Ada\.local\share\claude\versions\2.2.exe",
            r"C:\Users\Ada\.local\share\claude\versions",
            "claude",
        ),
    ] {
        assert_eq!((app(program).bundle().as_str(), app(program).name()), (bundle, name));
        assert_eq!(app(program).bundle(), app(updated).bundle());
        assert_eq!(app(bundle).name(), name);
        assert!(blocks(program, updated) && blocks(bundle, program) && blocks(bundle, updated), "{program}");
    }
    for path in [
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        r"C:\Program Files\JetBrains\IntelliJ IDEA 2024.3\bin\idea64.exe",
        r"C:\Backup\2026-12-29\tool.exe",
        r"C:\Tools\7.5",
    ] {
        assert_eq!(app(path).bundle().as_str(), path, "this is a part of the name");
    }
}

/// Its folder has the version in the middle.
#[test]
fn an_app_from_the_store_is_its_package() {
    let folder = r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop";
    let program = format!(r"{folder}_2.2450.6.0_x64__cv1g1gvanyjgm\WhatsApp.exe");
    let helper = format!(r"{folder}_2.2450.6.0_x64__cv1g1gvanyjgm\Helpers\Update.exe");
    let updated = format!(r"{folder}_2.2501.1.0_x64__cv1g1gvanyjgm\WhatsApp.exe");
    let bundle = format!("{folder}_cv1g1gvanyjgm");
    for program in [&program, &helper, &updated, &bundle] {
        assert_eq!((app(program).bundle().as_str(), app(program).name()), (&*bundle, "WhatsAppDesktop"));
        assert!(blocks(&bundle, program));
    }
    assert!(!blocks(
        &bundle,
        r"C:\Program Files\WindowsApps\MSTeams_24295.605.3225.8804_x64__8wekyb3d8bbwe\ms-teams.exe"
    ));
    let teams = app(r"C:\Program Files\WindowsApps\MSTeams_24295.605.3225.8804_x64__8wekyb3d8bbwe\ms-teams.exe");
    assert_eq!(teams.name(), "MSTeams");
}

/// Several apps can share a folder, such as those of Office.
#[test]
fn programs_in_one_folder_are_different_apps() {
    let office = |program: &str| format!(r"C:\Program Files\Microsoft Office\root\Office16\{program}");
    assert!(!blocks(&office("OUTLOOK.EXE"), &office("WINWORD.EXE")));
    assert!(blocks(r"C:\Program Files\Microsoft Office", &office("WINWORD.EXE")), "a rule can be for a folder");
    assert!(!blocks(r"C:\Program", FIREFOX));
    assert!(!blocks("/tmp/a", r"/tmp/a\b"), "on a Mac, this is one file");
}

#[test]
fn a_star_stands_for_any_part_of_a_path() {
    let discord = r"C:\Users\Ada\AppData\Local\Discord\app-1.0.9175\Discord.exe";
    for pattern in [
        r"C:\Users\*\AppData\Local\Discord",
        r"c:\users\*\discord.exe",
        r"C:\Users\Ada\AppData\Local\Discord\app-*\Discord.exe",
    ] {
        assert!(blocks(pattern, discord), "{pattern}");
    }
    assert!(!blocks(r"C:\Users\*\AppData\Roaming", discord));
    let rule: Rule = r"block C:\Program Files\Adobe* *".parse().unwrap();
    assert_eq!(rule.to_string(), r"block C:\Program Files\Adobe* *");
}

#[test]
fn a_rule_is_a_line_with_the_path_as_it_was_typed() {
    for line in [
        r"block C:\Program Files\Mozilla Firefox\firefox.exe *",
        r"allow \\server\share\tools\my app.exe *.example.com:443",
        r"block C:\Users\Ada\AppData\Local\Discord\Discord.exe calls until 2026-12-30 18:00",
    ] {
        assert_eq!(line.parse::<Rule>().unwrap().to_string(), line);
    }
}

#[test]
fn commands_and_lists_take_such_apps() {
    let command = |words: &[&str]| Options::parse(words).unwrap().step.command;
    let Command::Add(rule) = command(&["block", FIREFOX]) else { panic!("this is a rule") };
    assert_eq!((rule.action, rule.app), (Action::Block, App::At(app(FIREFOX))));
    let Command::Limit(_, part, _) = command(&["limit", "Default", FIREFOX, "1", "GB", "a", "day"]) else {
        panic!("this is a data limit")
    };
    assert_eq!(part.app, App::At(app(FIREFOX)));

    let list = r"
        C:\Program Files\Mozilla Firefox\firefox.exe *.example.com
        C:\Program Files\Mozilla Firefox\firefox.exe
        C:\Tools\my app.exe
        \\server\share\tools\app.exe *
    ";
    let list = OwnList::from(list);
    assert!(list.mistakes.is_empty(), "{:?}", list.mistakes);
    let entries = list.lines().flat_map(|line| &line.entries);
    let apps: Vec<String> = entries.map(|entry| format!("{} {}", entry.app, entry.destination)).collect();
    assert_eq!(
        apps,
        [
            r"C:\Program Files\Mozilla Firefox\firefox.exe *.example.com",
            r"C:\Program Files\Mozilla Firefox\firefox.exe *",
            r"C:\Tools\my app.exe *",
            r"\\server\share\tools\app.exe *",
        ]
    );
}

#[test]
fn the_log_names_the_programs_that_led_to_an_app() {
    let started_by =
        r"C:\Tools\backup.py (C:\Python\python.exe) < C:\Windows\System32\cmd.exe < C:\Windows\explorer.exe";
    assert_eq!(short_names(started_by), "backup.py, cmd.exe, explorer.exe");
    let as_someone_typed_it = r"Tools\backup.py (C:\Python\python.exe) < Tools/sync.py (C:\Python\python.exe) < C:/Tools/run.ps1 (C:\pwsh.exe)";
    assert_eq!(short_names(as_someone_typed_it), "backup.py, sync.py, run.ps1");
}

/// `do` takes several commands, each as a text. On a Mac, a backslash there stands for the letter behind it.
#[test]
fn a_backslash_in_a_path_is_only_a_backslash() {
    for (path, expected) in [
        (r"C:\Tools\app.exe", r"C:\Tools\app.exe"),
        (r#""C:\Program Files\App\app.exe""#, r"C:\Program Files\App\app.exe"),
        (r"'C:\Program Files\App\app.exe'", r"C:\Program Files\App\app.exe"),
        (r#""C:\Program Files\App\""#, r"C:\Program Files\App"),
        (r"\\server\share\app.exe", r"\\server\share\app.exe"),
        (r#""\\server\my share\app.exe""#, r"\\server\my share\app.exe"),
        (r"/Applications/Google\ Chrome.app", "/Applications/Google Chrome.app"),
    ] {
        let Command::Do(steps) = Options::parse(["do", &format!("block {path} example.com")]).unwrap().step.command
        else {
            panic!("this is `do`")
        };
        let rule = format!("block {expected} example.com").parse().unwrap();
        assert_eq!(steps[0].command, Command::Add(rule), "{path}");
    }
}

/// PowerShell and the older command prompt both take these quotes.
#[test]
fn a_command_to_paste_has_quotes_where_it_needs_them() {
    let command = |file: &str| {
        let text = how_to_go_back(file.as_ref());
        text.trim_end().rsplit_once("doorman import ").unwrap().1.to_string()
    };
    assert_eq!(command(r"C:\Doorman\state.txt"), r"C:\Doorman\state.txt");
    assert_eq!(command(r"C:\Users\Ada Lovelace\state.txt"), r#""C:\Users\Ada Lovelace\state.txt""#);
    assert_eq!(command("/Users/ada/My Mac.txt"), "'/Users/ada/My Mac.txt'");
}
