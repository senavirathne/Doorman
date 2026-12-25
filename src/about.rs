//! What Doorman says about itself: its version and its license, and since when it is on this Mac.

use std::fmt;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Moment;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const LICENSE: &str = include_str!("../LICENSE");

pub const GUIDE: &str = "https://github.com/senavirathne/Doorman/blob/main/docs/guide.md";
pub const RELEASES: &str = "https://github.com/senavirathne/Doorman/releases";
pub const ISSUES: &str = "https://github.com/senavirathne/Doorman/issues";
/// Those that Doorman's window leads to.
pub const OWN_PAGES: [&str; 2] = [GUIDE, RELEASES];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// When it first came to this Mac. None if nobody has written that down.
    pub installed: Option<Moment>,
    /// The latest time that the installer has replaced it.
    pub updated: Option<Moment>,
    /// Such as `macOS 26.1, Apple silicon`.
    pub system: String,
}

impl About {
    /// Takes the path of the rules. The installer adds a line to a file next to them each time, with the version.
    pub fn load(rules: &Path) -> Self {
        let text = fs::read_to_string(rules.with_extension("installed")).unwrap_or_default();
        let mut times = text.lines().filter_map(|line| line.rsplit_once(' ')?.0.parse().ok());
        Self { installed: times.next(), updated: times.next_back(), system: system() }
    }

    /// What it knows, each with its name.
    pub(crate) fn facts(&self) -> Vec<(&'static str, String)> {
        self.times().chain([("This Mac", self.system.clone()), ("License", "MIT".to_string())]).collect()
    }

    /// When someone installed and updated it, as far as it knows.
    pub(crate) fn times(&self) -> impl Iterator<Item = (&'static str, String)> {
        let known = |(name, time): (_, Option<Moment>)| {
            time.map(|time| (name, format!("{} {:02}:{:02}", time.day, time.hour, time.minute)))
        };
        [("Installed", self.installed), ("Updated", self.updated)].into_iter().filter_map(known)
    }
}

fn system() -> String {
    let answer = Command::new("/usr/bin/sw_vers").arg("-productVersion").output();
    let version = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).trim().to_string()).unwrap_or_default();
    let chip = if cfg!(target_arch = "aarch64") { "Apple silicon" } else { "Intel" };
    format!("macOS {version}, {chip}")
}

impl fmt::Display for About {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        writeln!(formatter, "Doorman {VERSION}")?;
        self.facts().iter().try_for_each(|(name, text)| writeln!(formatter, "{name}: {text}"))
    }
}
