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
fn shows_the_usage_when_the_arguments_are_wrong() {
    let output = Folder::new("usage").doorman(&["allow", "curl"]);
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().starts_with("usage:"));
}
