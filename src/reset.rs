//! Goes back to how Doorman was on the first day.

use std::fmt::{self, Display};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fs, process};

use crate::{Dismissed, Exported, Invalid, Settings, settings};

/// What someone wants to be as it was at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// How the menu and the window look for the user.
    Settings,
    /// The rules, profiles, lists and proxies.
    Rules,
    /// The log of connections and the data use.
    History,
    Everything,
}

/// What the installer puts there.
const FIRST_RULES: &str = include_str!("../Resources/doorman.rules");
/// How the names of all other files end that Doorman keeps next to the rules.
const OTHERS: [&str; 10] = [
    "ai-apps",
    "ai-changes",
    "blocklists",
    "keep-log",
    "lists",
    "off",
    "off-times",
    "profiles",
    "proxies",
    "streaming-sites",
];

impl Reset {
    pub(crate) const ALL: [Self; 4] = [Self::Settings, Self::Rules, Self::History, Self::Everything];

    /// The part that is for the whole Mac, which takes an administrator.
    pub(crate) fn for_mac(self, rules: &Path) -> io::Result<()> {
        if matches!(self, Self::Rules | Self::Everything) {
            // First, and in one step, so that the firewall never finds the rules missing.
            let new = rules.with_extension(format!("new-{}", process::id()));
            fs::write(&new, FIRST_RULES)?;
            fs::rename(new, rules)?;
            OTHERS.iter().try_for_each(|other| delete(&rules.with_extension(other)))?;
        }
        if matches!(self, Self::History | Self::Everything) {
            fs::write(wish_to_forget(rules), "")?;
        }
        Ok(())
    }

    /// The part that is the user's own.
    pub fn for_user(self, folder: &Path) -> io::Result<()> {
        if matches!(self, Self::Settings | Self::Everything) {
            Settings::default().save(folder)?;
        }
        if matches!(self, Self::History | Self::Everything) {
            Exported::new(folder).forget()?;
            Dismissed::new(folder).forget()?;
        }
        Ok(())
    }
}

/// The firewall has a part of the history in its memory. So it deletes the history itself, once this file is there.
fn wish_to_forget(rules: &Path) -> PathBuf {
    rules.with_extension("forget")
}

/// Whether someone wants the firewall to forget the history. That is true only once.
pub(crate) fn should_forget(rules: &Path) -> bool {
    fs::remove_file(wish_to_forget(rules)).is_ok()
}

/// A file or a folder, unless it is gone already.
pub(crate) fn delete(path: &Path) -> io::Result<()> {
    let result = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match result {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl FromStr for Reset {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        settings::read(text, &Self::ALL).map_err(|_| Invalid)
    }
}

impl Display for Reset {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Settings => "settings",
            Self::Rules => "rules",
            Self::History => "history",
            Self::Everything => "everything",
        })
    }
}
