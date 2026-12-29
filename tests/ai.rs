//! What an AI may change without an approval. Doorman can't tell it from other programs, so that has to be harmless.

use std::fs;
use std::path::PathBuf;

use doorman::{AiApps, AiChange, AiChanges, Moment, Options, Profiles, Undo, command_line};

const WHATSAPP: &str = "/Applications/WhatsApp.app";
const RULES: &str = "\
allow * *
allow /Applications/WhatsApp.app web.whatsapp.com
slow /Applications/WhatsApp.app * to 5 Mbit/s
pause /Applications/WhatsApp.app *.whatsapp.net above 8 Mbit/s over 60 s for 1 h
";
const BY: &str =
    "/bin/zsh < /Users/me/.local/bin/claude < /bin/zsh < /Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";

struct Folder(PathBuf);

impl Folder {
    /// WhatsApp is the app that an AI may restrict.
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("doorman-ai-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("doorman.rules"), RULES).unwrap();
        AiApps::new(folder.join("doorman.rules")).add(&WHATSAPP.parse().unwrap()).unwrap();
        Self(folder)
    }

    fn path(&self) -> PathBuf {
        self.0.join("doorman.rules")
    }

    fn rules(&self) -> String {
        fs::read_to_string(self.path()).unwrap()
    }

    /// As when an AI runs `doorman` with these words.
    fn run(&self, words: &str, minute: u8) -> Result<Vec<AiChange>, String> {
        let options = Options::parse(command_line::split(words).unwrap()).unwrap();
        AiChanges::new(self.path()).make(options.step, BY, at(minute))
    }

    fn undo(&self, which: Undo) -> usize {
        AiChanges::new(self.path()).undo(&which).unwrap()
    }

    fn changes(&self) -> Vec<String> {
        AiChanges::new(self.path()).list().unwrap().iter().map(|change| change.line.to_string()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn at(minute: u8) -> Moment {
    format!("2026-12-22 14:{minute:02}:00").parse().unwrap()
}

#[test]
fn someone_chooses_the_apps() {
    let folder = Folder::new("apps");
    let apps = AiApps::new(folder.path());
    let curl = "/usr/bin/curl".parse().unwrap();
    apps.add(&curl).unwrap();
    apps.add(&curl).unwrap();
    assert_eq!(fs::read_to_string(folder.0.join("doorman.ai-apps")).unwrap(), format!("{WHATSAPP}\n{curl}\n"));
    assert!(apps.remove(&curl).unwrap() && !apps.remove(&curl).unwrap());
    assert_eq!(apps.list().unwrap(), [WHATSAPP.parse().unwrap()]);
}

#[test]
fn an_ai_can_make_an_app_connect_less() {
    let folder = Folder::new("less");
    for line in [
        "block /Applications/WhatsApp.app media*.whatsapp.net",
        "block /Applications/WhatsApp.app web.whatsapp.com until 2026-12-22 18:00",
        "block /Applications/WhatsApp.app/Contents/PlugIns/Share.appex *",
        "slow /Applications/WhatsApp.app *.whatsapp.net to 1.1 Mbit/s",
        "pause /Applications/WhatsApp.app * above 5 Mbit/s over 10 s for 30 min",
        "block /Applications/WhatsApp.app calls",
    ] {
        assert_eq!(folder.run(line, 5).map(|changes| changes.len()), Ok(1), "{line}");
        assert!(folder.rules().starts_with(RULES) && folder.rules().ends_with(&format!("\n{line}\n")), "{line}");
    }
    assert_eq!(folder.changes().len(), 6);
    assert!(folder.run("slow /Applications/WhatsApp.app *.whatsapp.net to 3 Mbit/s", 6).is_ok(), "that was its own");
    assert_eq!(folder.changes().len(), 6);
    assert!(!folder.rules().contains("1.1 Mbit/s"));
}

/// Otherwise another program could do harm in the same way.
#[test]
fn everything_else_needs_the_password() {
    let folder = Folder::new("password");
    for words in [
        "allow /Applications/WhatsApp.app",
        "allow /Applications/WhatsApp.app example.com until 18:00",
        "block /usr/bin/curl",
        "block *",
        "block * example.com",
        "block /Applications/Whats*",
        "block /Applications",
        "block /Applications/WhatsApp.app web.whatsapp.com", // someone has allowed this
        "slow /Applications/WhatsApp.app * to 1 Mbit/s",     // someone has chosen another speed
        "slow /Applications/WhatsApp.app *.whatsapp.net to 8 Mbit/s", // that is faster than before
        "pause /Applications/WhatsApp.app *.whatsapp.net above 9 Mbit/s over 60 s for 1 h",
        "slow streaming to 1.1 Mbit/s",
        "remove /Applications/WhatsApp.app web.whatsapp.com",
        "slow /Applications/WhatsApp.app * never",
        "pause /Applications/WhatsApp.app *.whatsapp.net never",
        "limit Default 1 GB a day",
        "off",
        "on",
        "quit",
        "add-blocklist Gambling",
        "add-ai-app /usr/bin/curl",
        "--profile Travel block /Applications/WhatsApp.app",
        "do 'block /Applications/WhatsApp.app example.com' 'block /usr/bin/curl'",
        "block /Applications/WhatsApp.app example.com until 2020-01-01 10:00", // that is over
        "do 'block /Applications/WhatsApp.app example.com' 'block /Applications/WhatsApp.app until 2027-02-30 10:00'",
    ] {
        assert!(folder.run(words, 5).is_err(), "{words}");
        assert_eq!(folder.rules(), RULES, "{words}");
    }
    assert!(folder.changes().is_empty());
    let steps =
        "do 'block /Applications/WhatsApp.app a.com' '--profile Default block /Applications/WhatsApp.app b.com'";
    assert_eq!(folder.run(steps, 5).unwrap().len(), 2);
}

#[test]
fn everything_can_be_taken_back() {
    let folder = Folder::new("undo");
    let media = "block /Applications/WhatsApp.app media*.whatsapp.net";
    folder.run(media, 1).unwrap();
    folder.run("do 'block /Applications/WhatsApp.app a.com' 'block /Applications/WhatsApp.app b.com'", 2).unwrap();
    folder.run("pause /Applications/WhatsApp.app * above 5 Mbit/s over 10 s for 30 min", 3).unwrap();
    assert_eq!(folder.undo(Undo::Latest), 1);
    assert_eq!(folder.undo(Undo::Latest), 2, "one command made both");
    assert_eq!((folder.rules(), folder.changes()), (format!("{RULES}{media}\n"), vec![media.to_string()]));
    folder.run("slow /Applications/WhatsApp.app c.com to 1 Mbit/s", 4).unwrap();
    assert_eq!(folder.undo(Undo::Line(media.parse().unwrap())), 1);
    assert_eq!((folder.undo(Undo::All), folder.undo(Undo::All)), (1, 0));
    assert_eq!(folder.rules(), RULES);
}

/// Someone can change the rules at any time, and use another profile.
#[test]
fn only_changes_that_are_still_there_count() {
    let folder = Folder::new("present");
    let line = "block /Applications/WhatsApp.app media*.whatsapp.net";
    folder.run(line, 1).unwrap();
    let profiles = Profiles::new(folder.path());
    let travel = "Travel".parse().unwrap();
    profiles.add(&travel, "block-list".parse().unwrap()).unwrap();
    profiles.switch_to(&travel).unwrap();
    assert_eq!(folder.changes(), [line], "it is still in the other profile");
    assert_eq!(folder.undo(Undo::All), 1);
    let default = profiles.rules(&"Default".parse().unwrap()).unwrap();
    assert_eq!(default.load().unwrap().to_string(), RULES);

    folder.run(line, 2).unwrap();
    fs::write(folder.path(), "allow * *\n").unwrap();
    assert!(folder.changes().is_empty() && folder.undo(Undo::All) == 0);

    profiles.switch_to(&travel).unwrap();
    folder.run(line, 3).unwrap();
    profiles.switch_to(&"Default".parse().unwrap()).unwrap();
    profiles.remove(&travel).unwrap();
    assert!(folder.changes().is_empty(), "someone has removed its profile");
}

#[test]
fn a_change_says_what_it_does_and_who_made_it() {
    let folder = Folder::new("text");
    for (words, text) in [
        ("block /Applications/WhatsApp.app", "WhatsApp is blocked"),
        (
            "block /Applications/WhatsApp.app a.com until 2026-12-22 18:00",
            "WhatsApp is blocked at a.com until 2026-12-22 18:00",
        ),
        (
            "block /Applications/WhatsApp.app calls until 2026-12-22 18:00",
            "Calls and games in WhatsApp are blocked until 2026-12-22 18:00",
        ),
        ("slow /Applications/WhatsApp.app b.com to 1.1 Mbit/s", "WhatsApp gets at most 1.1 Mbit/s at b.com"),
        (
            "pause /Applications/WhatsApp.app * above 5 Mbit/s over 10 s for 30 min",
            "WhatsApp is blocked for 30 min when it downloads faster than 5 Mbit/s",
        ),
    ] {
        let change = folder.run(words, 5).unwrap().remove(0);
        assert_eq!((change.to_string().parse::<AiChange>().as_ref(), change.text().as_str()), (Ok(&change), text));
        assert_eq!(change.program(), "claude", "rather than the shells around it");
    }
    let mut change = folder.run("block /Applications/WhatsApp.app c.com", 5).unwrap().remove(0);
    change.by = "/bin/zsh < /usr/bin/login < /Applications/Utilities/Terminal.app/Contents/MacOS/Terminal".to_string();
    assert_eq!(change.program(), "Terminal");
    change.by = String::new();
    assert_eq!(change.program(), "A program");
}

/// A program that goes wild can't fill the rules.
#[test]
fn there_is_an_end_to_it() {
    let folder = Folder::new("many");
    let commands = (0..120).map(|number| format!("block /Applications/WhatsApp.app host-{number}.example.com"));
    let results: Vec<_> = commands.map(|command| folder.run(&command, 5).is_ok()).collect();
    assert_eq!(results.iter().filter(|is_done| **is_done).count(), 100);
}
