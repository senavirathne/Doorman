//! Strict mode, which only Windows needs: nothing connects while Doorman can't check it.

use std::path::PathBuf;
use std::process::Command as Program;
use std::{env, fs, process};

use doorman::{HELP, SHORT_HELP, StrictMode};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = env::temp_dir().join(format!("doorman-strict-{name}-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("doorman.rules"), "allow * *\n").unwrap();
        Self(folder)
    }

    fn rules(&self) -> PathBuf {
        self.0.join("doorman.rules")
    }

    /// Runs the command, and returns what it says.
    fn doorman(&self, words: &[&str]) -> (bool, String) {
        let program = env!("CARGO_BIN_EXE_doorman");
        let output = Program::new(program).arg("--rules").arg(self.rules()).args(words).output().unwrap();
        let said = String::from_utf8(output.stdout).unwrap() + &String::from_utf8(output.stderr).unwrap();
        (output.status.success(), said.trim_end().to_string())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn it_is_off_until_someone_chooses_it() {
    let folder = Folder::new("choice");
    let is_on = || StrictMode::is_on(&folder.rules());
    assert!(!is_on());
    for wanted in [true, true, false, false] {
        StrictMode::turn(&folder.rules(), wanted).unwrap();
        assert_eq!(is_on(), wanted);
    }
}

#[test]
fn the_terminal_turns_it_on_and_off() {
    let folder = Folder::new("terminal");
    assert!(!folder.doorman(&["strict"]).0, "on or off?");
    let (works, said) = folder.doorman(&["strict", "on"]);
    if cfg!(windows) {
        assert_eq!((works, said.as_str(), StrictMode::is_on(&folder.rules())), (true, "", true));
        assert!(folder.doorman(&["strict", "off"]).0 && !StrictMode::is_on(&folder.rules()));
    } else {
        // Before anybody has to approve it.
        assert_eq!((works, said.as_str()), (false, "doorman: Strict mode is only for Windows. A Mac doesn’t need it."));
    }
    for help in [HELP.as_str(), SHORT_HELP.as_str()] {
        assert_eq!(help.contains("doorman strict on"), cfg!(windows) && help == HELP.as_str());
    }
}
