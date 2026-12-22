//! The commands that read and change the rules file. They work on any platform.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output};

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("doorman-cli-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn doorman(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_doorman")).arg("--rules").arg(self.rules()).args(arguments).output().unwrap()
    }

    fn rules(&self) -> PathBuf {
        self.0.join("rules")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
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

#[test]
fn says_when_there_is_nothing_to_remove() {
    let output = Folder::new("nothing").doorman(&["remove", "/usr/bin/curl"]);
    assert!(!output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "doorman: there is no rule for /usr/bin/curl *\n");
}

/// Homebrew's commands are links, and macOS reports the program they lead to.
#[test]
fn a_rule_for_a_link_applies_to_the_program_behind_it() {
    let folder = Folder::new("link");
    let (program, link) = (folder.0.join("program"), folder.0.join("link"));
    fs::write(&program, "").unwrap();
    symlink(&program, &link).unwrap();
    assert!(folder.doorman(&["block", link.to_str().unwrap()]).status.success());
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), format!("block {} *\n", program.display()));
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
    doorman(&["schedule", "Travel", "sat-sun", "08:00-20:00"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list, sat sun 08:00-20:00)\n");
    doorman(&["schedule", "Travel", "never"]);
    doorman(&["slow", "*", "*.googlevideo.com", "to", "1.1", "Mbit/s"]);
    assert_eq!(doorman(&["rules"]), "allow * *\nslow * *.googlevideo.com to 1.1 Mbit/s\n");
    doorman(&["slow", "*", "*.googlevideo.com", "never"]);
    assert_eq!(doorman(&["rules"]), "allow * *\n");
    assert!(!folder.doorman(&["slow", "*", "*.googlevideo.com", "never"]).status.success());
    doorman(&["limit", "Travel", "500", "MB", "a", "day"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list, 500 MB a day)\n");
    doorman(&["limit", "Travel", "none"]);
    doorman(&["add-network", "Travel", "Hotel Zur Post", "a4:91:b1:00:11:22"]);
    assert_eq!(doorman(&["profiles"]), "* Default (block-list)\n  Travel (allow-list, on Hotel Zur Post)\n");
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
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "My ads: 2 entries\n");
    let mistake = "line 2: https://example.com/ads\n  HTTPS hides everything after the host. To block the whole site, write example.com.\n";
    assert_eq!(String::from_utf8(output.stderr).unwrap(), mistake);
    let list = folder.0.join("rules.lists/My ads.txt");
    assert_eq!(fs::read_to_string(&list).unwrap(), "# Name: My ads\nads.com  # ads\n203.0.113.*\n");
    let in_use = || fs::read_to_string(folder.0.join("rules.blocklists")).unwrap();
    assert_eq!(in_use(), "My ads\n");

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
fn shows_the_usage_when_the_arguments_are_wrong() {
    let output = Folder::new("usage").doorman(&["allow", "curl"]);
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().starts_with("usage:"));
}
