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

use crate::{End, Limit, Network, ProfileName, Rule, Rules, RulesFile, Schedule};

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
    /// When Doorman uses it by itself.
    pub schedule: Option<Schedule>,
    /// Where Doorman uses it by itself.
    pub networks: Vec<Network>,
    pub limit: Option<Limit>,
}

impl Profile {
    fn new(name: ProfileName, rules: &Rules, is_in_use: bool) -> Self {
        let (schedule, networks) = (rules.schedule().cloned(), rules.networks().cloned().collect());
        Self { name, kind: rules.kind(), is_in_use, schedule, networks, limit: rules.limit() }
    }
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

    /// The name of the profile in use. While Doorman is off, it is the one to go back to.
    pub fn current(&self) -> io::Result<ProfileName> {
        Ok(self.in_use()?.unwrap_or_else(default_name))
    }

    /// All profiles, sorted by name. None of them is in use while Doorman is off.
    pub fn list(&self) -> io::Result<Vec<Profile>> {
        let is_on = !self.is_off();
        let Some(in_use) = self.in_use()? else {
            return Ok(vec![Profile::new(default_name(), &RulesFile::new(&self.in_use).load()?, is_on)]);
        };
        let mut profiles = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let file = PathBuf::from(entry?.file_name());
            if file.extension().is_some_and(|extension| extension == "rules")
                && let Some(Ok(name)) = file.file_stem().and_then(|name| name.to_str()).map(str::parse)
            {
                let (rules, is_in_use) = (RulesFile::new(self.path(&name)).load()?, is_on && name == in_use);
                profiles.push(Profile::new(name, &rules, is_in_use));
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
        self.find(name)?;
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
        self.link(name)?;
        self.take_one_before()?; // this choice stays
        self.switch_on()
    }

    /// Whether no profile is in use. Then Doorman does nothing.
    pub fn is_off(&self) -> bool {
        self.off_marker().exists()
    }

    /// Uses no profile, until someone chooses one.
    pub fn switch_off(&self) -> io::Result<()> {
        fs::write(self.off_marker(), "")
    }

    /// Goes back to a profile: the one from before, or the one that belongs to the time or the network now.
    pub fn switch_on(&self) -> io::Result<()> {
        match fs::remove_file(self.off_marker()) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Uses a profile until `switch_back`, or until someone picks one. Returns it if that is a change.
    pub(crate) fn switch_for_now(&self, name: &ProfileName) -> io::Result<Option<ProfileName>> {
        let in_use = self.in_use()?.filter(|in_use| in_use != name);
        let Some(in_use) = in_use else { return Ok(None) };
        let before = self.file_with_one_before();
        if !before.exists() {
            fs::write(before, in_use.to_string())?;
        }
        self.link(name)?;
        Ok(Some(name.clone()))
    }

    /// Returns the profile that is in use again, if there is one to go back to.
    pub(crate) fn switch_back(&self) -> io::Result<Option<ProfileName>> {
        let Some(before) = self.take_one_before()?.filter(|name| self.path(name).exists()) else { return Ok(None) };
        self.link(&before)?;
        Ok(Some(before))
    }

    /// The profile in use, if Doorman switched to it by itself.
    pub(crate) fn in_use_for_now(&self) -> io::Result<Option<ProfileName>> {
        if self.file_with_one_before().exists() { self.in_use() } else { Ok(None) }
    }

    /// Holds the name of the profile to go back to. No profile can have the file's name.
    fn file_with_one_before(&self) -> PathBuf {
        self.folder.join(".before")
    }

    fn take_one_before(&self) -> io::Result<Option<ProfileName>> {
        let file = self.file_with_one_before();
        match fs::read_to_string(&file) {
            Ok(name) => fs::remove_file(file).map(|()| name.parse().ok()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// In all profiles.
    pub fn end_rules_until_restart(&self) -> io::Result<()> {
        let is_over = |rule: &Rule| rule.until == Some(End::Restart);
        for profile in self.list()? {
            let file = self.rules(&profile.name)?;
            if file.load()?.iter().any(is_over) {
                file.change(|rules| rules.remove_where(is_over))?;
            }
        }
        Ok(())
    }

    /// Has Doorman use this profile on a network, and no other one.
    pub fn add_network(&self, name: &ProfileName, network: Network) -> io::Result<()> {
        self.find(name)?;
        for profile in self.list()? {
            let is_this = |other: &Network| other.router == network.router;
            if profile.name == *name || profile.networks.iter().any(is_this) {
                self.rules(&profile.name)?.change(|rules| {
                    rules.remove_networks(is_this);
                    if profile.name == *name {
                        rules.add_network(network.clone());
                    }
                })?;
            }
        }
        Ok(())
    }

    /// Says whether the profile had this network.
    pub fn remove_network(&self, name: &ProfileName, network: &str) -> io::Result<bool> {
        self.rules(name)?.change(|rules| rules.remove_networks(|other| other.name == network))
    }

    pub fn remove(&self, name: &ProfileName) -> io::Result<()> {
        self.find(name)?;
        if self.current()? == *name {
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

    /// Such as `/etc/doorman.off`. It is there while Doorman is off.
    fn off_marker(&self) -> PathBuf {
        self.in_use.with_extension("off")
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
        write!(formatter, "{} {} ({}", if self.is_in_use { '*' } else { ' ' }, self.name, self.kind)?;
        if let Some(limit) = &self.limit {
            write!(formatter, ", {}", limit.amount())?;
            limit.until.map_or(Ok(()), |end| write!(formatter, " until {}", End::At(end)))?;
        }
        if let Some(schedule) = &self.schedule {
            write!(formatter, ", {schedule}")?;
        }
        self.networks.iter().try_for_each(|network| write!(formatter, ", on {}", network.name))?;
        formatter.write_str(")")
    }
}

impl fmt::Display for UnknownKind {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("expected \"allow-list\", \"block-list\" or \"ask\"")
    }
}

impl Error for UnknownKind {}
