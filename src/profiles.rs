//! Profiles: rules for different occasions, such as a journey with little mobile data.
//!
//! Each is a rules file in a folder, such as `/etc/doorman.profiles/Travel.rules`. `/etc/doorman.rules` is a
//! link to the one in use, so whatever reads or changes the rules works on that one.

use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::{ProfileName, RulesFile};

/// What the rules are before anyone adds a profile.
const DEFAULT: &str = "Default";

/// What a profile does with a connection that no other rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only what the rules allow may connect.
    AllowList,
    /// Everything may connect, except what the rules block.
    BlockList,
    /// Doorman asks.
    Ask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: ProfileName,
    pub kind: Kind,
    pub is_in_use: bool,
}

pub struct Profiles {
    in_use: PathBuf,
    folder: PathBuf,
}

impl Profiles {
    /// Takes the path of the file that the firewall reads.
    pub fn new(rules: impl Into<PathBuf>) -> Self {
        let in_use = rules.into();
        Self { folder: in_use.with_extension("profiles"), in_use }
    }

    /// All profiles, sorted by name.
    pub fn list(&self) -> io::Result<Vec<Profile>> {
        let Some(in_use) = self.in_use()? else {
            let kind = RulesFile::new(&self.in_use).load()?.kind();
            return Ok(vec![Profile { name: default_name(), kind, is_in_use: true }]);
        };
        let mut profiles = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let file = PathBuf::from(entry?.file_name());
            if file.extension().is_some_and(|extension| extension == "rules")
                && let Some(Ok(name)) = file.file_stem().and_then(|name| name.to_str()).map(str::parse)
            {
                let kind = RulesFile::new(self.path(&name)).load()?.kind();
                profiles.push(Profile { is_in_use: name == in_use, name, kind });
            }
        }
        profiles.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(profiles)
    }

    /// The file that the firewall reads.
    pub fn file_in_use(&self) -> &Path {
        &self.in_use
    }

    /// A profile's rules.
    pub fn rules(&self, name: &ProfileName) -> io::Result<RulesFile> {
        let is_only_one = self.in_use()?.is_none();
        Ok(RulesFile::new(if is_only_one { self.in_use.clone() } else { self.path(name) }))
    }

    pub fn add(&self, name: &ProfileName, kind: Kind) -> io::Result<()> {
        self.adopt_rules()?;
        let file = File::create_new(self.path(name)).map_err(|error| match error.kind() {
            ErrorKind::AlreadyExists => io::Error::new(error.kind(), format!("there already is a profile {name}")),
            _ => error,
        });
        file?.write_all(kind.first_rules().as_bytes())
    }

    /// Puts the profile's rules into force.
    pub fn switch_to(&self, name: &ProfileName) -> io::Result<()> {
        self.adopt_rules()?;
        self.find(name)?;
        self.link(name)
    }

    pub fn remove(&self, name: &ProfileName) -> io::Result<()> {
        if self.find(name)?.is_in_use {
            return Err(io::Error::other(format!("the profile {name} is in use, so switch to another one first")));
        }
        fs::remove_file(self.path(name))
    }

    fn find(&self, name: &ProfileName) -> io::Result<Profile> {
        let profile = self.list()?.into_iter().find(|profile| profile.name == *name);
        profile.ok_or_else(|| io::Error::new(ErrorKind::NotFound, format!("there is no profile {name}")))
    }

    fn path(&self, name: &ProfileName) -> PathBuf {
        self.folder.join(format!("{name}.rules"))
    }

    /// The profile that the link leads to. None if the rules are still a file of their own.
    fn in_use(&self) -> io::Result<Option<ProfileName>> {
        match fs::read_link(&self.in_use) {
            Ok(target) if target.parent() == Some(&self.folder) => {
                Ok(target.file_stem().and_then(|name| name.to_str()?.parse().ok()))
            }
            Err(error) if !matches!(error.kind(), ErrorKind::InvalidInput | ErrorKind::NotFound) => Err(error),
            _ => Ok(None),
        }
    }

    /// Turns the rules into a profile, the first time that there is more than one.
    fn adopt_rules(&self) -> io::Result<()> {
        if self.in_use()?.is_some() {
            return Ok(());
        }
        let name = default_name();
        let rules = RulesFile::new(&self.in_use).load()?.to_string();
        fs::create_dir_all(&self.folder)?;
        File::create_new(self.path(&name))
            .and_then(|mut file| file.write_all(rules.as_bytes()))
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", self.path(&name).display())))?;
        self.link(&name)
    }

    /// Takes one step, so the firewall never finds the rules missing.
    fn link(&self, name: &ProfileName) -> io::Result<()> {
        let new = self.in_use.with_extension(format!("new-{}", std::process::id()));
        let _ = fs::remove_file(&new);
        symlink(self.path(name), &new)?;
        fs::rename(&new, &self.in_use)
    }
}

fn default_name() -> ProfileName {
    DEFAULT.parse().expect("a valid name")
}

impl Kind {
    /// What a new profile of this kind starts with.
    fn first_rules(self) -> &'static str {
        match self {
            Self::AllowList => {
                "\
# Only what the rules below allow may connect.
block * *

# macOS checks certificates with the first, and signs in to networks such as a hotel's with the others.
allow /usr/libexec/trustd *
allow /usr/libexec/captiveagent *
allow /System/Library/CoreServices/Captive Network Assistant.app *
"
            }
            Self::BlockList => {
                "\
# Everything may connect, except what the rules below block.
allow * *
"
            }
            Self::Ask => {
                "\
# Doorman asks about each app that the rules below don't cover. These are macOS itself.
allow /System *
allow /usr/libexec *
allow /usr/sbin *
"
            }
        }
    }
}

/// The text isn't a kind of profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownKind;

impl FromStr for Kind {
    type Err = UnknownKind;

    fn from_str(text: &str) -> Result<Self, UnknownKind> {
        match text {
            "allow-list" => Ok(Self::AllowList),
            "block-list" => Ok(Self::BlockList),
            "ask" => Ok(Self::Ask),
            _ => Err(UnknownKind),
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::AllowList => "allow-list",
            Self::BlockList => "block-list",
            Self::Ask => "ask",
        })
    }
}

/// One line of the list that `doorman profiles` shows.
impl fmt::Display for Profile {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {} ({})", if self.is_in_use { '*' } else { ' ' }, self.name, self.kind)
    }
}

impl fmt::Display for UnknownKind {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("expected \"allow-list\", \"block-list\" or \"ask\"")
    }
}

impl Error for UnknownKind {}
