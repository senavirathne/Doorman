//! Saving all that people have set up to a file, and loading it again.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use doorman::{
    AiChanges, Automatic, Changes, Choice, Moment, Options, PC, Preview, Profiles, Question, Router, Settings,
    Snapshot, Snapshots, StrictMode, command_line, read_text,
};

/// What someone has set up, in the words of the commands. The programs are there on every machine.
const SETUP: [&str; 27] = [
    "block /usr/bin/env example.com",
    "allow '*' example.org until 2027-01-01 10:00",
    "block /bin/sh calls until restart",
    "limit Default YouTube 500 MB a day",
    "add-profile Work allow-list",
    "allow /usr/bin/env a.com --profile Work",
    "allow /usr/bin/env b.com --profile Work",
    "slow '*' a.com to 2 Mbit/s --profile Work",
    "slow streaming to 1.1 Mbit/s --profile Work",
    "pause '*' '*' above 5 Mbit/s over 30 s for 2 h --profile Work",
    "limit Work 1 GB until 2026-12-25 18:00",
    PROXY,
    "proxy use work /usr/bin/env a.com country:DE --profile Work",
    "proxy use none /usr/bin/env b.com --profile Work",
    "schedule Work mon-fri 09:00-17:00",
    "add-network Work Office a4:91:b1:00:11:22",
    "add-profile Travel ask",
    "schedule Travel 2026-12-27 18:00 to 2026-12-29 08:00",
    "schedule off sat 00:00-24:00",
    "add-blocklist Gambling",
    "add-blocklist https://lists.example/ads.txt",
    "import-blocklist 'My ads' ads.txt",
    "add-streaming-site TV '*.tv.example'",
    "remove-streaming-site YouTube",
    "add-ai-app /usr/bin/env",
    "keep-log 60 days",
    "profile Work",
];

/// Its name and password mustn't be in any file that people share.
const PROXY: &str = "proxy add work socks5://anna:secret@127.0.0.1:1080";

fn now() -> Moment {
    "2026-12-24 14:00:00".parse().unwrap() // a Thursday
}

/// A folder of its own stands for a Mac, whose user has settings too.
struct Mac(PathBuf);

impl Mac {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("doorman-snapshot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("ads.txt"), "# Name: My ads\nads.example  # ads\n*.track.example\n").unwrap();
        fs::write(folder.join("doorman.rules"), "# Mine\nallow * *\n").unwrap();
        Self(folder)
    }

    fn with(name: &str, commands: &[&str]) -> Self {
        let mac = Self::new(name);
        commands.iter().for_each(|command| drop(mac.run(command).unwrap()));
        mac
    }

    fn rules(&self) -> PathBuf {
        self.0.join("doorman.rules")
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.0)
    }

    fn changes<T>(&self, act: impl FnOnce(&Changes) -> T) -> T {
        let router = || Err::<Router, _>(io::Error::other("this Mac isn't on a network"));
        let file = |name: &Path| read_text(&self.0.join(name));
        let settings = Some(self.settings());
        act(&Changes { rules: &self.rules(), now: now(), router: &router, file: &file, settings })
    }

    /// As someone types it in Terminal, and then approves it.
    fn run(&self, command: &str) -> Result<String, String> {
        let step = Options::parse(command_line::split(command).unwrap()).unwrap().step;
        self.changes(|changes| changes.make(step)).map_err(|error| error.to_string())
    }

    /// What someone has to approve.
    fn question(&self, command: &str) -> Result<Question, String> {
        let step = Options::parse(command_line::split(command).unwrap()).unwrap().step;
        self.changes(|changes| Question::new(&step, changes, None, ""))
    }

    fn state(&self) -> Snapshot {
        Snapshot::of(&self.rules(), Some(self.settings()), now()).unwrap()
    }

    /// Loads a file with this text.
    fn load(&self, text: &str) -> Result<String, String> {
        fs::write(self.0.join("state.txt"), text).unwrap();
        self.run("import state.txt")
    }

    /// The texts of all files that Doorman has, without the states that it has saved, and without the proxies.
    fn files(&self) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().path()) {
            let folder = if entry.is_dir() { fs::read_dir(&entry).unwrap().collect() } else { Vec::new() };
            let inside = folder.into_iter().map(|file| file.unwrap().path());
            for file in inside.chain(entry.is_file().then(|| entry.clone())) {
                let name = file.strip_prefix(&self.0).unwrap().display().to_string().replace('\\', "/");
                files.insert(name, fs::read_to_string(&file).unwrap());
            }
        }
        files.retain(|name, _| name.starts_with("doorman.") && !name.starts_with("doorman.saved/"));
        files.remove("doorman.proxies");
        files
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// People and AIs can read it.
#[test]
fn a_file_has_what_someone_has_set_up() {
    let mac = Mac::with(
        "text",
        &["add-profile Work allow-list", "schedule off sat 00:00-24:00", "import-blocklist 'My ads' ads.txt", "off"],
    );
    fs::write(mac.0.join("settings"), "theme dark\n").unwrap();
    let version = doorman::VERSION;
    let of_system = if cfg!(windows) {
        r"    # Windows finds out with the first whether a network works, and gets the list of those who make certificates from the other.
    allow C:\Windows\System32\svchost.exe *.msftconnecttest.com
    allow C:\Windows\System32\svchost.exe ctldl.windowsupdate.com
"
    } else {
        "    # macOS checks certificates with the first, and signs in to networks such as a hotel's with the others.
    allow /usr/libexec/trustd *
    allow /usr/libexec/captiveagent *
    allow /System/Library/CoreServices/Captive Network Assistant.app *
"
    };
    let expected = format!(
        "\
Saved by Doorman {version} on 2026-12-24 14:00:00
# Rules, profiles, lists and settings. They show which apps and sites you use, so keep this file private.
# To load it, click “Load from a file…” in Doorman’s settings, or type “doorman import <file>” in a terminal.

use Default
off

profile Default
    # Mine
    allow * *

profile Work
    # Only what the rules below allow may connect.
    block * *

{of_system}
blocklists
    My ads

off-times
    use sat 00:00-24:00

list My ads
    # Name: My ads
    ads.example  # ads
    *.track.example

settings
    speeds Mbit/s
    menu-data today
    mode simple
    pin off
    theme dark
    warnings list

end
"
    );
    assert_eq!(mac.state().to_string(), expected);
}

#[test]
fn a_file_brings_everything_to_another_mac() {
    let mac = Mac::with("from", &SETUP);
    fs::write(mac.0.join("settings"), "speeds MB/s\nmenu-data month\nmode advanced\npin on\ntheme dark\n").unwrap();
    let text = mac.state().to_string();
    assert_eq!(text.parse::<Snapshot>().unwrap(), mac.state(), "{text}");
    assert_eq!(text.parse::<Snapshot>().unwrap().settings, Some(mac.settings()));

    let other = Mac::new("to");
    other.load(&text).unwrap();
    let (files, expected) = (other.files(), mac.files());
    assert_eq!(files.keys().collect::<Vec<_>>(), expected.keys().collect::<Vec<_>>());
    for (name, text) in &expected {
        assert_eq!(files[name].trim_end(), text.trim_end(), "{name}");
    }
    assert_eq!(Profiles::new(other.rules()).current().unwrap().to_string(), "Work");
}

/// Nothing from before stays, and nobody else's files go.
#[test]
fn loading_replaces_what_is_there() {
    let empty = Mac::new("empty");
    let mac = Mac::with("full", &SETUP);
    mac.run("off").unwrap();
    let step = Options::parse(["block", "/usr/bin/env", "c.com"]).unwrap().step;
    AiChanges::new(mac.rules()).make(step, "claude", now()).unwrap();
    fs::write(mac.0.join("doorman.rules.backup"), "mine").unwrap();
    mac.load(&empty.state().to_string()).unwrap();
    let files = mac.files();
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(names, ["doorman.profiles/Default.rules", "doorman.rules", "doorman.rules.backup"]);
    assert_eq!(files["doorman.rules"], "# Mine\nallow * *\n");
    assert!(!Profiles::new(mac.rules()).is_off());
}

/// Only a PC needs it. On a Mac it changes nothing, so nobody has to read about it there, but the file keeps it for a PC.
#[test]
fn a_file_has_strict_mode() {
    let pc = Mac::new("strict");
    StrictMode::turn(&pc.rules(), true).unwrap();
    let text = pc.state().to_string();
    assert!(text.contains("\n\nstrict\n    on\n\n"), "{text}");

    let other = Mac::new("strict-other");
    fs::write(other.0.join("state.txt"), &text).unwrap();
    let question = other.question("import state.txt").map(|question| question.text);
    if cfg!(windows) {
        let change = "turn strict mode on, so that nothing connects while it can’t check it";
        assert_eq!(question, Ok(format!("load the state from today 14:00, with this change:\n1. {change}")));
        for (state, is_on) in [(&text, true), (&Mac::new("strict-off").state().to_string(), false)] {
            other.load(state).unwrap();
            assert_eq!(StrictMode::is_on(&other.rules()), is_on);
        }
    } else {
        let nothing = "Doorman is already set up like this, so there is nothing to load.";
        assert_eq!(question, Err(nothing.to_string()));
    }
    let wrong = text.replace("\nstrict\n    on\n", "\nstrict\n    off\n");
    assert_eq!(other.load(&wrong), Err("This file is damaged. “off” isn’t the word on".to_string()));
}

/// Each sentence is one that Doorman uses for that change alone.
#[test]
fn people_read_first_what_changes() {
    let old = Mac::with("sentences", &["block /usr/bin/env a.com", "add-profile Travel ask", "keep-log 7 days"]);
    let setup = ["allow /usr/bin/env a.com", "allow /usr/bin/env b.com", "add-profile Work ask", "off"];
    let new = Mac::with("sentences-new", &setup);
    fs::write(new.0.join("settings"), "theme dark\nwarnings notify\n").unwrap();
    fs::write(old.0.join("state.txt"), new.state().to_string()).unwrap();

    let question = old.question("import state.txt").unwrap();
    let expected = "\
load the state from today 14:00, with these 8 changes:
1. remove the rule “block /usr/bin/env a.com”, in the profile “Default”
2. allow env (/usr/bin/env) at a.com and b.com, in the profile “Default”
3. add the profile “Work”, which asks about each app
4. turn itself off, so that every app can connect
5. remove the profile “Travel” with its rules
6. delete connections from its log after 30 days. That can delete connections now
7. use the dark theme
8. show a notification for a serious warning";
    assert_eq!((question.text.as_str(), question.list), (expected, None));

    let same = new.state().to_string();
    fs::write(new.0.join("state.txt"), &same).unwrap();
    let nothing = "Doorman is already set up like this, so there is nothing to load.";
    assert_eq!(new.question("import state.txt"), Err(nothing.to_string()));
    let files = new.files();
    assert_eq!(new.load(&same), Err(nothing.to_string()));
    assert_eq!(new.files(), files);
}

/// A state can have hundreds of rules. Nobody should have to approve something that is hidden from them.
#[test]
fn a_long_list_of_changes_is_complete() {
    let mac = Mac::new("long");
    let rules: String = (0..400).map(|index| format!("allow /usr/bin/app-{index} *\n")).collect();
    let state = mac.state().to_string().replace("    allow * *\n", &indented(&rules));
    fs::write(mac.0.join("state.txt"), state).unwrap();
    let question = mac.question("import state.txt").unwrap();
    assert_eq!(question.text, "load the state from today 14:00, with the 401 changes that you have just read");
    let list = question.list.unwrap();
    assert!(list.contains("\n401. allow app-399 (/usr/bin/app-399) everywhere"), "{list}");
}

fn indented(text: &str) -> String {
    text.lines().map(|line| format!("    {line}\n")).collect()
}

/// If the commands behind the sentences do the same as loading the file, the sentences leave nothing out.
#[test]
fn the_sentences_say_everything() {
    let small = ["allow /usr/bin/env a.com", "slow '*' a.com to 1 Mbit/s", "limit Default YouTube 1 GB a day"];
    let other = [
        "add-profile Work block-list",
        "add-network Work Home a4:91:b1:00:11:33",
        "schedule off sun 00:00-24:00",
        "import-blocklist 'My ads' other.txt",
        "import-blocklist Mine ads.txt",
        "remove-blocklist Mine",
        "add-streaming-site YouTube '*.video.example'",
        "add-ai-app /bin/sh",
        "keep-log forever",
        "on",
    ];
    for (index, (old, new)) in
        [(&[][..], &SETUP[..]), (&SETUP, &[]), (&small, &SETUP), (&SETUP, &small), (&SETUP, &other), (&other, &SETUP)]
            .into_iter()
            .enumerate()
    {
        let mac = |kind: &str| Mac::new(&format!("{kind}-{index}"));
        let (by_hand, by_file, source) = (mac("hand"), mac("file"), mac("source"));
        for (mac, commands) in [(&by_hand, old), (&by_file, old), (&source, new)] {
            mac.run(PROXY).unwrap();
            fs::write(mac.0.join("other.txt"), "b.example\n").unwrap();
            commands.iter().for_each(|command| drop(mac.run(command).unwrap()));
        }
        let state = source.state();
        by_file.load(&state.to_string()).unwrap();
        let steps = state.steps_from(&by_hand.state());
        assert!(!steps.is_empty());
        for step in steps {
            let command = format!("{:?}", step.command);
            let router = || Err::<Router, _>(io::Error::other("no network"));
            let file = |name: &Path| state.list(name);
            let changes = Changes { rules: &by_hand.rules(), now: now(), router: &router, file: &file, settings: None };
            changes.make(step).unwrap_or_else(|error| panic!("{index}: {command}: {error}"));
        }
        assert_eq!(in_order(&by_hand), in_order(&by_file), "{index}");
    }
}

/// What counts of a Mac's files. The order of the rules, comments, lists that are off, and the start of a limit don't.
fn in_order(mac: &Mac) -> BTreeMap<String, Vec<String>> {
    let without_start = |line: &str| match line.split_once(" from ") {
        Some((limit, rest)) if line.starts_with("limit") => {
            format!("{limit}{}", rest.split_once(" until ").map(|(_, end)| format!(" until {end}")).unwrap_or_default())
        }
        _ => line.to_string(),
    };
    let lines = |text: &str| {
        let lines = text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#'));
        let mut lines: Vec<String> = lines.map(without_start).collect();
        lines.sort();
        lines
    };
    let mut files: BTreeMap<_, _> = mac.files().iter().map(|(name, text)| (name.clone(), lines(text))).collect();
    // An address that is off is a comment. Where loading leaves no file, a command leaves an empty one, or the usual value.
    files.retain(|_, lines| !lines.is_empty() && *lines != ["30 days"]);
    // This one has no meaning, because Doorman's own addresses are comments when they are off.
    let sites = doorman::StreamingSites::new(mac.rules()).list().unwrap();
    files.insert("streaming".to_string(), sites.iter().map(|address| format!("{address:?}")).collect());
    files
}

/// They can have names and passwords. A state only says which connections go through which proxy.
#[test]
fn no_file_has_a_proxy() {
    let mac = Mac::with("proxies", &SETUP);
    let text = mac.state().to_string();
    assert!(text.contains("\n    proxy work /usr/bin/env site:a.com\n"), "{text}");
    for secret in ["anna", "secret", "1080", "socks5"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    let proxies = || fs::read_to_string(mac.0.join("doorman.proxies")).unwrap();
    let before = proxies();
    mac.load(&Mac::new("proxies-empty").state().to_string()).unwrap();
    assert_eq!(proxies(), before, "the ones on this Mac stay");
    for (_, file) in Snapshots::of_mac(&mac.rules()).list() {
        assert!(!read_text(&file).unwrap().contains("secret"));
    }

    // Without it, these connections fail. They never go past a proxy in secret.
    let note = format!(
        "Some connections go through the proxy work then. No file has its address, so if this {PC} doesn’t have it, add \
         it: doorman proxy add work <address>"
    );
    let other = Mac::new("proxies-other");
    let state: Snapshot = text.parse().unwrap();
    assert_eq!(state.preview(&other.state(), None).unwrap().notes, [&*note]);
    assert!(other.load(&text).unwrap().starts_with(&format!("{note}\n")));
    let state: Snapshot = text.replace("    slow streaming to 1.1 Mbit/s\n", "").parse().unwrap();
    assert_eq!(state.preview(&other.state(), None).unwrap().notes, [""; 0], "the present rules use it already");
}

#[test]
fn a_wrong_or_damaged_file_changes_nothing() {
    let mac = Mac::with("damaged", &SETUP);
    let text = mac.state().to_string();
    let before = mac.files();
    let cut = |at: &str| text.split_once(at).unwrap().0.to_string();
    let replaced = |old: &str, new: &str| {
        assert!(text.contains(old), "{old}");
        text.replacen(old, new, 1)
    };
    let line_of = |old: &str| text.lines().position(|line| line == old).unwrap() + 1;
    let not_ours = "This isn’t a saved state of Doorman. Use a file from “Save to a file…” or “doorman export”.";
    let no_end = "This file isn’t complete, because its end is missing.";
    for (text, problem) in [
        (String::new(), not_ours.to_string()),
        ("Dear Anna,\nthank you!\n".to_string(), not_ours.to_string()),
        ("program,host,port\n/usr/bin/curl,a.com,443\n".to_string(), not_ours.to_string()),
        (cut("\nend\n"), no_end.to_string()),
        (cut("profile Work"), no_end.to_string()),
        (
            replaced("    block /usr/bin/env example.com", "    blok /usr/bin/env example.com"),
            format!(
                "This file is damaged. Line {}: expected \"allow|block <app> <destination>\", found \"blok /usr/bin/env example.com\"",
                line_of("    block /usr/bin/env example.com")
            ),
        ),
        (
            replaced("    use sat 00:00-24:00", "    use sat 00:00-25:00"),
            format!(
                "This file is damaged. Line {}: expected a line such as \"use mon-fri 09:00-17:00\", found \"use sat 00:00-25:00\"",
                line_of("    use sat 00:00-24:00")
            ),
        ),
        (
            replaced("    https://lists.example/ads.txt", "    http://lists.example/ads.txt"),
            "This file is damaged. “http://lists.example/ads.txt” is neither the address nor the name of a list"
                .to_string(),
        ),
        (
            replaced("    *.tv.example TV", "    *.tv.example"),
            "This file is damaged. “*.tv.example” isn’t an address and the name of its site".to_string(),
        ),
        (
            replaced("\nai-apps\n    /usr", "\nai-apps\n    usr"),
            "This file is damaged. “usr/bin/env” isn’t the full path of an app".to_string(),
        ),
        (
            replaced("    60 days", "    60 dogs"),
            "This file is damaged. “60 dogs” isn’t a time, a size or the word forever".to_string(),
        ),
        (
            replaced("use Work", "use Home"),
            "This file is damaged. It has no profile Home, although that is in use".to_string(),
        ),
        (
            replaced("profile Travel", "profile Work"),
            format!("This file is damaged. Line {}: “profile Work” is there twice", line_of("profile Work")),
        ),
        (
            replaced("streaming-sites", "streaming"),
            format!("This file is damaged. Line {}: Doorman doesn’t know “streaming”", line_of("streaming-sites")),
        ),
        (
            replaced("profile Travel", "profile ../Travel"),
            format!(
                "This file is damaged. Line {}: “../Travel” can’t be the name of a profile",
                line_of("profile Travel")
            ),
        ),
    ] {
        assert_eq!(mac.load(&text), Err(problem.clone()));
        assert_eq!(mac.question("import state.txt").map(drop), Err(problem), "nobody is asked");
        assert_eq!(mac.files(), before);
    }
    assert_eq!(Snapshots::of_mac(&mac.rules()).list().len(), 0, "so there is nothing to go back to");
}

/// Whoever goes back to an older Doorman should know why it can't read the file.
#[test]
fn a_file_from_a_newer_version_asks_for_an_update() {
    let mac = Mac::new("newer");
    let text = mac.state().to_string();
    let from = |version: &str, text: &str| text.replacen(doorman::VERSION, version, 1);
    let new_section = text.replacen("\nend\n", "\nsomething-new\n    1\n\nend\n", 1);
    let problem = format!(
        "This file is from Doorman 99.1.0-beta.2, and this is Doorman {}. Update Doorman first.",
        doorman::VERSION
    );
    assert_eq!(mac.load(&from("99.1.0-beta.2", &new_section)), Err(problem));
    assert!(mac.load(&from("0.1.0", &new_section)).unwrap_err().contains("Doorman doesn’t know “something-new”"));
    let same = mac.load(&from("99.1.0", &text)).unwrap_err();
    assert!(same.contains("nothing to load"), "it can be read, so the version doesn't matter: {same}");
}

/// This is how the first version with such files wrote it. It has to load forever.
#[test]
fn an_older_file_still_loads() {
    let mac = Mac::new("older");
    mac.load(include_str!("state-0.7.6.txt")).unwrap();
    let files = mac.files();
    for (name, expected) in [
        (
            "doorman.rules",
            "block * *\nallow /usr/bin/curl 300.1.1.1\nuse mon tue 09:00-00:00\nslow streaming to 1.1 Mbit/s\n",
        ),
        ("doorman.profiles/Default.rules", "allow * *\nlimit 1 GB a day from 2026-12-20 10:00\n"),
        ("doorman.keep-log", "30 days\n100 MB\n"),
        ("doorman.lists/My ads.txt", "# Name: My ads\nads.example  # ads\n\n# Trackers\n*.track.example\n"),
    ] {
        assert_eq!(files.get(name).map(String::as_str), Some(expected), "{name} in {files:?}");
    }
}

/// Both are text files, and people mix them up.
#[test]
fn says_which_kind_of_file_it_is() {
    let mac = Mac::with("kinds", &["import-blocklist 'My ads' ads.txt"]);
    let is_list = "This is a block list, not a saved state of Doorman. Import it under Blocklists, \
        or in a terminal with “doorman import-blocklist <name> <file>”.";
    assert_eq!(mac.run("import ads.txt"), Err(is_list.to_string()));
    assert_eq!(mac.question("import ads.txt").map(drop), Err(is_list.to_string()));
    fs::write(mac.0.join("state.txt"), mac.state().to_string()).unwrap();
    let is_state = "This is a saved state of Doorman, not a block list. Load it under Settings, \
        or in a terminal with “doorman import <file>”.";
    assert_eq!(mac.run("import-blocklist Mine state.txt"), Err(is_state.to_string()));
    assert_eq!(mac.question("import-blocklist Mine state.txt").map(drop), Err(is_state.to_string()));
}

/// Also after another file, or a reset.
#[test]
fn people_can_go_back() {
    let mac = Mac::with("back", &SETUP);
    fs::write(mac.0.join("settings"), "theme dark\n").unwrap();
    let (first, before) = (mac.state(), mac.files());
    let saved = Snapshots::of_mac(&mac.rules());
    let empty = Mac::new("back-empty").state().to_string();
    for change in ["import empty.txt", "reset rules", "reset everything"] {
        fs::write(mac.0.join("empty.txt"), &empty).unwrap();
        let answer = mac.run(change).unwrap();
        assert_ne!(mac.files(), before, "{change}");
        let (time, file) = saved.list().remove(0);
        assert_eq!(time, now());
        let import = format!("import {}", command_line::quote(&file.display().to_string()));
        let expected = format!("What was there before is saved. To go back: doorman {import}\n");
        assert!(answer.ends_with(&expected), "{change}: {answer}");
        assert_eq!(read_text(&file).unwrap().parse::<Snapshot>().unwrap(), first, "with the settings of the user");
        mac.run(&import).unwrap();
        assert_eq!(in_order(&mac), in_order(&Mac::with("back-same", &SETUP)), "{change}");
    }
    let count = saved.list().len();
    mac.run("reset history").unwrap();
    assert_eq!(saved.list().len(), count, "a file can't have the history");
}

/// So that they don't grow without end.
#[test]
fn only_the_latest_states_stay() {
    let mac = Mac::new("latest");
    let saved = Snapshots::of_mac(&mac.rules());
    fs::create_dir_all(mac.0.join("doorman.saved")).unwrap();
    fs::write(mac.0.join("doorman.saved/mine.txt"), "mine").unwrap();
    let state = |minute: u8| Snapshot::of(&mac.rules(), None, Moment { minute, ..now() }).unwrap();
    for minute in 0..8 {
        saved.add(&state(minute)).unwrap();
    }
    saved.add(&state(7)).unwrap(); // within the same second
    let minutes: Vec<u8> = saved.list().iter().map(|(time, _)| time.minute).collect();
    assert_eq!(minutes, [7, 7, 6, 5, 4]);
    assert_eq!(fs::read_to_string(mac.0.join("doorman.saved/mine.txt")).unwrap(), "mine", "nobody else's file");
}

/// Windows' clock can give both files the same time.
#[test]
fn of_two_states_within_a_second_the_later_one_comes_first() {
    let mac = Mac::new("same-second");
    let saved = Snapshots::of_mac(&mac.rules());
    let state = Snapshot::of(&mac.rules(), None, now()).unwrap();
    let files = [(); 3].map(|()| saved.add(&state).unwrap());
    let time = fs::metadata(&files[0]).unwrap().modified().unwrap();
    for file in &files {
        fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
    }
    let list: Vec<_> = saved.list().into_iter().map(|(_, file)| file).collect();
    assert_eq!(list, files.into_iter().rev().collect::<Vec<_>>());
}

/// At another time, or on another network, that says nothing.
#[test]
fn what_doorman_has_chosen_by_itself_does_not_count() {
    let mac = Mac::with("for-now", &["add-profile Work ask", "schedule Work daily 09:00-17:00"]);
    let automatic = Automatic::new(Profiles::new(mac.rules()));
    let switch = automatic.check(now(), &[]).unwrap().unwrap();
    assert_eq!(switch.to, Choice::Profile("Work".parse().unwrap()));
    let text = mac.state().to_string();
    assert!(text.contains("\nuse Default\n"), "{text}");

    // Whoever loads it gets the profile whose time it is, although Doorman has just used it.
    fs::write(mac.0.join("state.txt"), text.replace("block-list", "ask").replace("allow * *", "allow /bin/sh *"))
        .unwrap();
    mac.run("import state.txt").unwrap();
    assert_eq!(Profiles::new(mac.rules()).current().unwrap().to_string(), "Default");
    assert_eq!(automatic.check(now(), &[]).unwrap().map(|switch| switch.to), Some(switch.to));
    let evening = Moment { hour: 18, ..now() };
    let back = automatic.check(evening, &[]).unwrap().unwrap();
    assert_eq!(back.to, Choice::Profile("Default".parse().unwrap()));
}

/// Such as of a file from last year. It would only confuse whoever reads what changes.
#[test]
fn what_is_over_does_not_count() {
    let (mac, source) = (Mac::new("over"), Mac::new("over-source"));
    let over = "allow /bin/sh * until 2026-12-24 13:00\nlimit 1 GB from 2026-12-20 10:00 until 2026-12-21 10:00\n\
        use 2026-12-20 10:00 to 2026-12-21 10:00\n";
    fs::write(source.rules(), format!("# Mine\nallow * *\n{over}")).unwrap();
    assert!(mac.load(&source.state().to_string()).unwrap_err().contains("nothing to load"));
}

/// Someone with a mistake in the rules needs this the most.
#[test]
fn a_mistake_in_the_present_rules_stops_nobody() {
    let mac = Mac::with("mistake", &["add-profile Work ask"]);
    let text = mac.state().to_string();
    fs::write(mac.rules(), "alow everything\n").unwrap();
    fs::write(mac.0.join("doorman.blocklists"), "ads:\n").unwrap();
    mac.load(&text).unwrap();
    assert_eq!(mac.state().to_string(), text);
}

/// Its path can be different on another Mac.
#[test]
fn says_which_apps_are_missing() {
    let mac = Mac::new("missing");
    let text = mac.state().to_string().replace("allow * *", "allow /Users/anna/Tool.app *");
    let state: Snapshot = text.parse().unwrap();
    let Preview { changes, notes } = state.preview(&mac.state(), None).unwrap();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(notes, ["There is no app at /Users/anna/Tool.app yet, so check the path."]);
    let answer = mac.load(&text).unwrap();
    assert!(answer.starts_with("There is no app at /Users/anna/Tool.app yet, so check the path.\n"), "{answer}");
}
