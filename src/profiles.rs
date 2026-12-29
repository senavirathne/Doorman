//! Profiles: rules for different occasions, such as a journey with little mobile data.
//!
//! Each is a rules file in a folder, such as `/etc/doorman.profiles/Travel.rules`. `/etc/doorman.rules` is a
//! link to the one in use, so whatever reads or changes the rules works on that one.
//!
//! People can also choose Off, by hand or for set times. Then `/etc/doorman.off` is there, and the link leads to the
//! profile to go back to.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::files::{self, delete, read_if_there};
use crate::{End, Invalid, Limit, Network, ProfileName, Router, Rule, Rules, RulesFile, Schedule, Switch, system};

/// What the rules are before anyone adds a profile.
const DEFAULT: &str = "Default";
/// What the marker has while Doorman is off by itself.
const OFF_FOR_NOW: &str = "for now\n";
/// Files in the folder. No profile can have these names.
const BEFORE: &str = ".before";
const PLAN: &str = ".plan";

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
    pub schedules: Vec<Schedule>,
    /// Where Doorman uses it by itself.
    pub networks: Vec<Network>,
    pub limit: Option<Limit>,
}

/// What people choose from in the list of profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Profile(ProfileName),
    /// No profile, so that Doorman does nothing.
    Off,
}

impl Profile {
    fn new(name: ProfileName, rules: &Rules, is_in_use: bool) -> Self {
        let (schedules, networks) = (rules.schedules().cloned().collect(), rules.networks().cloned().collect());
        Self { name, kind: rules.kind(), is_in_use, schedules, networks, limit: rules.limit() }
    }
}

/// What someone has chosen. Doorman goes back to it after it has switched by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    /// If Doorman is off, the one behind it.
    pub profile: ProfileName,
    pub is_off: bool,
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
        let (is_on, in_use) = (!self.is_off(), self.current()?);
        let profile = |name: ProfileName| {
            let (rules, is_in_use) = (RulesFile::new(self.file(&name)?).load()?, is_on && name == in_use);
            Ok(Profile::new(name, &rules, is_in_use))
        };
        self.names()?.into_iter().map(profile).collect()
    }

    /// Sorted.
    fn names(&self) -> io::Result<Vec<ProfileName>> {
        if self.in_use()?.is_none() {
            return Ok(vec![default_name()]);
        }
        let files = fs::read_dir(&self.folder)?.map(|entry| Ok(PathBuf::from(entry?.file_name())));
        let name = |file: PathBuf| {
            file.extension().filter(|extension| *extension == "rules")?;
            file.file_stem()?.to_str()?.parse().ok()
        };
        let mut names: Vec<ProfileName> = files.collect::<io::Result<Vec<_>>>()?.into_iter().filter_map(name).collect();
        names.sort();
        Ok(names)
    }

    /// The file that the firewall reads.
    pub fn file_in_use(&self) -> &Path {
        &self.in_use
    }

    /// The file with the times of a choice. A profile has them among its rules.
    pub fn times_of(&self, choice: &Choice) -> io::Result<RulesFile> {
        match choice {
            Choice::Profile(name) => self.rules(name),
            Choice::Off => Ok(RulesFile::new(self.in_use.with_extension("off-times"))),
        }
    }

    /// When Doorman switches itself off.
    pub fn off_times(&self) -> io::Result<Vec<Schedule>> {
        Ok(self.times_of(&Choice::Off)?.load()?.schedules().cloned().collect())
    }

    /// A profile's rules.
    pub fn rules(&self, name: &ProfileName) -> io::Result<RulesFile> {
        self.find(name)?;
        self.file(name).map(RulesFile::new)
    }

    /// Of a profile that is there.
    fn file(&self, name: &ProfileName) -> io::Result<PathBuf> {
        let is_only_one = self.in_use()?.is_none();
        Ok(if is_only_one { self.in_use.clone() } else { self.path(name) })
    }

    /// The rules of each profile as they are in its file, also with a mistake.
    pub(crate) fn texts(&self) -> io::Result<BTreeMap<ProfileName, String>> {
        self.names()?.into_iter().map(|name| Ok((name.clone(), read_if_there(&self.file(&name)?)?))).collect()
    }

    /// Has these profiles from now on, and no others. The firewall finds rules there all the time.
    pub(crate) fn replace(&self, texts: &BTreeMap<ProfileName, String>, chosen: &Chosen) -> io::Result<()> {
        let old = self.names()?;
        fs::create_dir_all(&self.folder)?;
        texts.iter().try_for_each(|(name, text)| files::replace(&self.path(name), text))?;
        self.link(&chosen.profile)?;
        old.iter().filter(|name| !texts.contains_key(name)).try_for_each(|name| delete(&self.path(name)))?;
        [BEFORE, PLAN].iter().try_for_each(|file| delete(&self.folder.join(file)))?;
        if chosen.is_off { self.switch_off() } else { self.switch_on() }
    }

    pub fn add(&self, name: &ProfileName, kind: Kind) -> io::Result<()> {
        if name.to_string().parse() == Ok(Choice::Off) {
            return Err(io::Error::other(format!("{name} stands for no profile, so choose another name")));
        }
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

    fn choice_now(&self) -> io::Result<Choice> {
        Ok(if self.is_off() { Choice::Off } else { Choice::Profile(self.current()?) })
    }

    /// Whether no profile is in use. Then Doorman does nothing.
    pub fn is_off(&self) -> bool {
        self.off_marker().exists()
    }

    /// Uses no profile, until someone chooses one, or the time or the network changes.
    pub fn switch_off(&self) -> io::Result<()> {
        fs::write(self.off_marker(), "")
    }

    /// Goes back to a profile: the one from before, or the one that belongs to the time or the network now.
    pub fn switch_on(&self) -> io::Result<()> {
        delete(&self.off_marker())
    }

    /// Whether someone has chosen Off. The marker says so if Doorman has done it by itself.
    fn is_off_by_hand(&self) -> bool {
        fs::read_to_string(self.off_marker()).is_ok_and(|text| text != OFF_FOR_NOW)
    }

    /// Uses this until `switch_back`, or until someone chooses. Returns it if that is a change.
    pub(crate) fn switch_for_now(&self, choice: &Choice) -> io::Result<Option<Choice>> {
        let now = self.choice_now()?;
        if now == *choice {
            return Ok(None);
        }
        let before = self.chosen()?;
        fs::create_dir_all(&self.folder)?;
        fs::write(self.folder.join(BEFORE), before.to_string())?;
        match choice {
            Choice::Profile(name) => {
                self.link(name)?;
                self.switch_on()?;
            }
            Choice::Off => {
                fs::write(self.off_marker(), OFF_FOR_NOW)?;
                self.link(&before.profile)?; // someone can switch it on meanwhile
            }
        }
        Ok(Some(choice.clone()))
    }

    pub(crate) fn chosen(&self) -> io::Result<Chosen> {
        let before = self.before()?;
        let is_off = self.is_off_by_hand() || before.as_ref().is_some_and(|before| before.is_off);
        Ok(Chosen { profile: before.map_or_else(|| self.current(), |before| Ok(before.profile))?, is_off })
    }

    /// Returns what is in use again, if that is a change.
    pub(crate) fn switch_back(&self) -> io::Result<Option<Choice>> {
        let is_there = |before: &Chosen| self.find(&before.profile).is_ok();
        let Some(Chosen { profile, is_off }) = self.take_one_before()?.filter(is_there) else { return Ok(None) };
        let last = self.choice_now()?;
        self.link(&profile)?;
        if !self.is_off_by_hand() {
            if is_off { self.switch_off() } else { self.switch_on() }?;
        }
        Ok(Some(self.choice_now()?).filter(|now| *now != last))
    }

    /// What the time or the network has asked for, until `remember` says something else. A restart doesn't matter.
    pub(crate) fn last_plan(&self) -> io::Result<Option<Switch>> {
        read(&self.folder.join(PLAN))
    }

    pub(crate) fn remember(&self, plan: Option<&Switch>) -> io::Result<()> {
        let Some(plan) = plan else { return delete(&self.folder.join(PLAN)) };
        fs::create_dir_all(&self.folder)?;
        fs::write(self.folder.join(PLAN), plan.to_string())
    }

    /// None unless Doorman has switched by itself.
    fn before(&self) -> io::Result<Option<Chosen>> {
        read(&self.folder.join(BEFORE))
    }

    fn take_one_before(&self) -> io::Result<Option<Chosen>> {
        let before = self.before()?;
        delete(&self.folder.join(BEFORE)).map(|()| before)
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

    /// The one that Doorman uses on the network with this router.
    pub(crate) fn of_network(&self, router: Router) -> io::Result<Option<ProfileName>> {
        let has_it = |profile: &Profile| profile.networks.iter().any(|network| network.router == router);
        Ok(self.list()?.into_iter().find(has_it).map(|profile| profile.name))
    }

    /// Has Doorman use this profile on a network, and no other one. Returns the one that has had it until now.
    pub fn add_network(&self, name: &ProfileName, network: Network) -> io::Result<Option<ProfileName>> {
        self.find(name)?;
        let before = self.of_network(network.router)?;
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
        Ok(before)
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
        match fs::symlink_metadata(&self.in_use) {
            Ok(file) if file.is_symlink() => {}
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => return Ok(None),
        }
        let target = fs::read_link(&self.in_use)?;
        let is_profile = target.parent() == Some(&self.folder);
        Ok(target.file_stem().filter(|_| is_profile).and_then(|name| name.to_str()?.parse().ok()))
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
        if self.current()? == *name && !self.path(name).exists() {
            return Ok(()); // it is the only one, and still a file of its own
        }
        let new = self.in_use.with_extension(format!("new-{}", std::process::id()));
        let _ = fs::remove_file(&new);
        system::link(self.path(name), &new)?;
        fs::rename(&new, &self.in_use)
    }
}

fn default_name() -> ProfileName {
    DEFAULT.parse().expect("a valid name")
}

impl Kind {
    /// What a new profile of this kind starts with.
    pub(crate) fn first_rules(self) -> &'static str {
        match self {
            // Its services share one program, so only these sites are open to them.
            Self::AllowList if cfg!(windows) => {
                r"# Only what the rules below allow may connect.
block * *

# Windows finds out with the first whether a network works, and gets the list of those who make certificates from the other.
allow C:\Windows\System32\svchost.exe *.msftconnecttest.com
allow C:\Windows\System32\svchost.exe ctldl.windowsupdate.com
"
            }
            // Not all of its folder, because it has programs there that any script can use, such as curl.
            Self::Ask if cfg!(windows) => {
                r"# Doorman asks about each app that the rules below don't cover. These are Windows itself.
allow C:\Windows\explorer.exe *
allow C:\Windows\ImmersiveControlPanel *
allow C:\Windows\SystemApps *
allow C:\Windows\UUS *
allow C:\Windows\System32\backgroundTaskHost.exe *
allow C:\Windows\System32\lsass.exe *
allow C:\Windows\System32\MoUsoCoreWorker.exe *
allow C:\Windows\System32\ntoskrnl.exe *
allow C:\Windows\System32\SIHClient.exe *
allow C:\Windows\System32\smartscreen.exe *
allow C:\Windows\System32\spoolsv.exe *
allow C:\Windows\System32\svchost.exe *
allow C:\ProgramData\Microsoft\Windows Defender *
allow C:\Program Files\Windows Defender *
"
            }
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

/// None if there is no such file, or nothing that makes sense.
fn read<T: FromStr>(file: &Path) -> io::Result<Option<T>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text.parse().ok()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The name of the profile, and a second line if Doorman was off.
impl FromStr for Chosen {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (profile, is_off) = text.strip_suffix("\noff").map_or((text, false), |profile| (profile, true));
        Ok(Self { profile: profile.parse()?, is_off })
    }
}

impl fmt::Display for Chosen {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}{}", self.profile, if self.is_off { "\noff" } else { "" })
    }
}

impl FromStr for Choice {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if text.trim().eq_ignore_ascii_case("off") { Ok(Self::Off) } else { text.parse().map(Self::Profile) }
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Profile(name) => name.fmt(formatter),
            Self::Off => formatter.write_str("Off"),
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
        self.schedules.iter().try_for_each(|schedule| write!(formatter, ", {schedule}"))?;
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
