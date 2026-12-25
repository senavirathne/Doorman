use std::fs;
use std::path::PathBuf;

use doorman::{Action, Connection, RulesFile};

/// A rules file in a folder of its own, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("doorman-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("rules")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn curl() -> Connection {
    Connection {
        app: "/usr/bin/curl".parse().unwrap(),
        host: None,
        address: "93.184.216.34:443".parse().unwrap(),
        is_call: false,
    }
}

#[test]
fn a_missing_file_has_no_rules() {
    let folder = Folder::new("missing");
    assert_eq!(RulesFile::new(folder.file()).load().unwrap().decide(&curl()), None);
}

#[test]
fn an_edit_applies_to_the_next_connection() {
    let folder = Folder::new("edit");
    let file = RulesFile::new(folder.file());
    fs::write(folder.file(), "block /usr/bin/curl *\n").unwrap();
    assert_eq!(file.load().unwrap().decide(&curl()), Some(Action::Block));
    fs::write(folder.file(), "allow /usr/bin/curl *\n").unwrap();
    assert_eq!(file.load().unwrap().decide(&curl()), Some(Action::Allow));
}

#[test]
fn a_change_is_saved_with_the_comments() {
    let folder = Folder::new("save");
    fs::write(folder.file(), "# mine\n").unwrap();
    RulesFile::new(folder.file()).change(|rules| rules.add("block /usr/bin/curl *".parse().unwrap())).unwrap();
    assert_eq!(fs::read_to_string(folder.file()).unwrap(), "# mine\nblock /usr/bin/curl *\n");
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1, "leaves no temporary file");
}

#[test]
fn a_mistake_is_reported_with_the_file_and_line() {
    let folder = Folder::new("mistake");
    fs::write(folder.file(), "deny /usr/bin/curl *\n").unwrap();
    let error = RulesFile::new(folder.file()).load().unwrap_err().to_string();
    assert!(error.starts_with(&format!("{}: line 1: expected", folder.file().display())), "{error}");
}

#[test]
fn a_mistake_is_never_overwritten() {
    let folder = Folder::new("overwrite");
    fs::write(folder.file(), "deny /usr/bin/curl *\n").unwrap();
    let added = RulesFile::new(folder.file()).change(|rules| rules.add("allow * *".parse().unwrap()));
    assert!(added.is_err());
    assert_eq!(fs::read_to_string(folder.file()).unwrap(), "deny /usr/bin/curl *\n");
}
