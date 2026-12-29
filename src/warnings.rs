//! What is worth a look among all that the apps have contacted, and what someone has dismissed. Doorman only warns.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fmt, fs};

use crate::exported::hash;
use crate::files::delete;
use crate::question::list_of;
use crate::rule::is_local;
use crate::site::domain_of;
use crate::words::error_of_system;
use crate::{
    Action, Advice, App, AppPath, Contact, Day, Destination, Host, Invalid, Rule, Signatures, Signer, Unverified,
    command_line, imitated, is_browser,
};

/// The most important ones come first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarningKind {
    /// The name of a host looks like a well-known site.
    Imitation,
    /// An app wanted to reach a host on a list against phishing and scams.
    Scam,
    /// A list blocks what an app probably needs.
    Mistake,
    /// Nobody can confirm who has made an app.
    Unverified,
    /// An app does something for the first time. This is an experiment.
    Unusual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: WarningKind,
    /// The app, or the folder of the apps, that it is about.
    pub app: AppPath,
    /// None if it is about everything that the app does.
    pub to: Option<Destination>,
    pub text: String,
}

/// Doorman has to know an app for so many days before anything about it is unusual.
const DAYS_TO_LEARN: i64 = 7;
/// Folders with many programs without a verified publisher. Each has one warning, or people would stop reading.
const FOLDERS: [(&str, &str); 4] = [
    ("/opt/homebrew", HOMEBREW),
    ("/usr/local/Cellar", HOMEBREW),
    // Installers unpack their programs there, with other names each time.
    ("/private/var/folders", TEMPORARY),
    ("/private/tmp", TEMPORARY),
];
const HOMEBREW: &str = "Homebrew";
const TEMPORARY: &str = "Temporary programs";

impl Warning {
    /// For each kind, what happens most often comes first.
    pub fn all(contacts: &[Contact], today: Day) -> Vec<Self> {
        let mut contacts: Vec<&Contact> = contacts.iter().collect();
        contacts.sort_by_key(|contact| Reverse(contact.allowed + contact.blocked));
        let single = contacts.iter().filter_map(|contact| Self::about(contact));
        let mut warnings: Vec<Self> = single.chain(unverified(&contacts)).chain(unusual(&contacts, today)).collect();
        warnings.sort_by_key(|warning| warning.kind);
        warnings
    }

    /// About an app's connections to a host alone. None for most of them.
    pub fn about(contact: &Contact) -> Option<Self> {
        let host = if let Host::Name(host) = &contact.to.host { Some(host) } else { None };
        let site = host.and_then(imitated).filter(|_| !contact.is_blocked && contact.allowed > 0);
        let block = contact.block.as_ref().filter(|_| contact.is_blocked);
        let (kind, text) = match (site, block) {
            (Some(site), _) => (
                WarningKind::Imitation,
                format!(
                    "This looks like {site}, but it is another address. Enter nothing there. If you already have, change \
                     that password at {site}."
                ),
            ),
            // A page can lead a browser there, and Doorman has stopped it.
            (_, Some(block)) if block.advice == Advice::Keep && !is_browser(&contact.app) => {
                (WarningKind::Scam, format!("{} {}", block.headline(), block.reason()))
            }
            (_, Some(block)) if block.advice == Advice::Review => {
                (WarningKind::Mistake, format!("{} {}", block.headline(), block.reason()))
            }
            _ => return None,
        };
        Some(Self { kind, app: contact.app.clone(), to: Some(contact.to.clone()), text })
    }

    /// Whether it may interrupt someone, because it is almost certain.
    pub fn is_urgent(&self) -> bool {
        matches!(self.kind, WarningKind::Imitation | WarningKind::Scam)
    }

    /// What it is about, such as `Claude → s-cdn.anthropic.com`.
    pub fn title(&self) -> String {
        let app = self.folder().unwrap_or(self.app.name());
        self.to.as_ref().map_or(app.to_string(), |to| format!("{app} → {to}"))
    }

    /// What would stop it. None if Doorman does that already, or if nobody can say.
    pub fn rule(&self) -> Option<Rule> {
        let block = |app: App, host: Host| {
            Some(Rule { action: Action::Block, app, destination: Destination { host, port: None }, until: None })
        };
        match (self.kind, self.to.as_ref().map(|to| &to.host)) {
            // For every app and the whole site
            (WarningKind::Imitation, Some(Host::Name(host))) => {
                block(App::Any, Host::Domain(domain_of(host).parse().ok()?))
            }
            (WarningKind::Unverified, _) if self.folder().is_none() => block(App::At(self.app.clone()), Host::Any),
            _ => None,
        }
    }

    /// What people call the folder that it is about. None if it is about a single app.
    fn folder(&self) -> Option<&'static str> {
        FOLDERS.iter().find(|(folder, _)| *folder == self.app.as_str()).map(|(_, name)| *name)
    }

    /// What someone dismisses. The same app and host can be worth another look for another reason.
    pub fn key(&self) -> String {
        let to = self.to.as_ref().map(ToString::to_string).unwrap_or_default();
        format!("{} {} {to}", self.kind, self.app)
    }

    /// The app and the destination that a key is about.
    pub(crate) fn subject(key: &str) -> Option<(AppPath, Option<Destination>)> {
        let (_, rest) = key.split_once(' ')?;
        let (app, to) = rest.rsplit_once(' ')?; // an app's path can hold spaces
        Some((app.parse().ok()?, (!to.is_empty()).then(|| to.parse()).transpose().ok()?))
    }
}

/// Nobody can confirm who has made these apps. A check that macOS couldn't finish says nothing about them.
fn unverified(contacts: &[&Contact]) -> Vec<Warning> {
    let mut apps: Vec<(&AppPath, Unverified)> = Vec::new();
    for app in contacts.iter().filter(|contact| !contact.is_blocked).map(|contact| &contact.app) {
        let all = contacts.iter().filter(|contact| contact.app == *app).copied();
        if !apps.iter().any(|(known, _)| *known == app)
            && let Some(reason) = Signatures::of(all).unverified()
        {
            apps.push((app, reason));
        }
    }
    let is_invalid = |(_, reason): &(&AppPath, Unverified)| matches!(reason, Unverified::Invalid { .. });
    apps.sort_by_key(|app| !is_invalid(app)); // because that is never usual
    let warning = |app: AppPath, text: String| Warning { kind: WarningKind::Unverified, app, to: None, text };
    let mut warnings = Vec::new();
    for (folder, name) in FOLDERS {
        let Ok(folder) = folder.parse::<AppPath>() else { continue };
        let is_inside = |app: &(&AppPath, Unverified)| folder.contains(app.0) && !is_invalid(app);
        let (inside, others): (Vec<_>, Vec<_>) = apps.into_iter().partition(is_inside);
        apps = others;
        if !inside.is_empty() {
            let programs: Vec<&AppPath> = inside.iter().map(|(app, _)| *app).collect();
            warnings.push(warning(folder, about_folder(name, &programs)));
        }
    }
    apps.into_iter().map(|(app, reason)| warning(app.clone(), about_signature(reason))).chain(warnings).collect()
}

/// What macOS has confirmed, and what that means.
fn about_signature(reason: Unverified) -> String {
    let advice = "If you don’t know where it is from, block it.";
    match reason {
        Unverified::AdHoc => format!(
            "This app has only an ad hoc signature, so its publisher is unverified. That is usual for tools that people \
             build themselves. {advice}"
        ),
        Unverified::Certificate => format!(
            "Somebody has signed this app with a certificate that {}, so its publisher is unverified. That is usual for \
             apps that a company makes for itself. {advice}",
            if cfg!(windows) { "Windows doesn’t trust" } else { "isn’t from Apple" }
        ),
        Unverified::Invalid { code, .. } => format!(
            "The signature of this app is invalid ({}). Somebody has changed the app after it was signed, \
             or {} has taken its certificate back. Install it again from its maker, or block it.",
            error_of_system(code),
            if cfg!(windows) { "someone" } else { "Apple" }
        ),
        _ => format!("This app has no signature, so nobody can say who made it. {advice}"),
    }
}

fn about_folder(name: &str, programs: &[&AppPath]) -> String {
    const MOST: usize = 6;
    let mut names: Vec<String> = programs.iter().take(MOST).map(|app| app.name().to_string()).collect();
    names.sort();
    let names = list_of(&names);
    let programs = match programs.len() {
        1 => format!("{names}, whose publisher is unverified"),
        number @ ..=MOST => format!("{number} programs without a verified publisher: {names}"),
        number => format!("{number} programs without a verified publisher, such as {names}"),
    };
    if name == HOMEBREW {
        format!(
            "Homebrew has installed {programs}. That is usual there. If you don’t know Homebrew, find out who has \
             installed it."
        )
    } else {
        format!(
            "A folder for temporary files has {programs}. Installers use such folders, but harmful programs do too. If \
             you haven’t installed anything lately, find out where this comes from."
        )
    }
}

/// The first address without a name that an app connects to, once Doorman knows the app for a while.
fn unusual(contacts: &[&Contact], today: Day) -> Vec<Warning> {
    let age = |contact: &Contact| today.number() - contact.first.day.number();
    let is_nameless = |contact: &Contact| matches!(contact.to.host, Host::Address(address) if !is_local(address));
    let mut apps = BTreeMap::<&AppPath, Vec<&Contact>>::new();
    for contact in contacts {
        apps.entry(&contact.app).or_default().push(contact);
    }
    let warning = |(app, contacts): (&AppPath, Vec<&Contact>)| {
        let is_known = contacts.iter().any(|contact| age(contact) >= DAYS_TO_LEARN);
        let is_apple = Signatures::of(contacts.iter().copied()).signer() == Some(&Signer::Apple);
        let first = contacts.into_iter().filter(|contact| is_nameless(contact)).min_by_key(|contact| contact.first)?;
        let is_usual = is_apple || is_browser(app);
        let is_new = is_known && age(first) < DAYS_TO_LEARN && !is_usual;
        is_new.then(|| Warning {
            kind: WarningKind::Unusual,
            app: app.clone(),
            to: Some(first.to.clone()),
            text: format!(
                "{} has connected to an address without a name for the first time. That is often harmless, such as for a \
                 call or a game.",
                app.name()
            ),
        })
    };
    apps.into_iter().filter_map(warning).collect()
}

impl WarningKind {
    const ALL: [(Self, &str); 5] = [
        (Self::Imitation, "imitation"),
        (Self::Scam, "scam"),
        (Self::Mistake, "mistake"),
        (Self::Unverified, "unsigned"), // as in the second beta, so that what someone has dismissed stays away
        (Self::Unusual, "unusual"),
    ];
}

impl fmt::Display for WarningKind {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let name = Self::ALL.iter().find(|(kind, _)| kind == self).map(|(_, name)| *name);
        formatter.write_str(name.unwrap_or_default())
    }
}

impl FromStr for WarningKind {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::ALL.iter().find(|(_, name)| *name == text).map(|(kind, _)| *kind).ok_or(Invalid)
    }
}

/// A line for the app in the menu bar.
impl fmt::Display for Warning {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { kind, app, to, text } = self;
        let to = to.as_ref().map(ToString::to_string).unwrap_or_default();
        write!(formatter, "{kind}\t{app}\t{to}\t{text}")
    }
}

impl FromStr for Warning {
    type Err = Invalid;

    fn from_str(line: &str) -> Result<Self, Invalid> {
        let [kind, app, to, text] = line.splitn(4, '\t').collect::<Vec<_>>()[..] else { return Err(Invalid) };
        let to = if to.is_empty() { None } else { Some(to.parse()?) };
        Ok(Self { kind: kind.parse()?, app: app.parse()?, to, text: text.to_string() })
    }
}

/// For Terminal, with the commands that help.
pub fn warnings_text(warnings: &[Warning]) -> String {
    if warnings.is_empty() {
        return "Nothing is worth a look right now.\n".to_string();
    }
    let command = |name: &str, warning: &Warning| {
        let to = warning.to.as_ref().map(ToString::to_string);
        command_line::join([name.to_string(), warning.app.to_string()].into_iter().chain(to))
    };
    let text = |warning: &Warning| {
        let more = match warning.kind {
            WarningKind::Scam | WarningKind::Mistake => {
                Some(format!("  More about it:  doorman {}\n", command("explain", warning)))
            }
            _ => warning.rule().map(|rule| format!("  To stop it:     doorman {}\n", command_line::join(rule.words()))),
        };
        let Warning { text, .. } = warning;
        format!(
            "{}\n  {text}\n{}  To dismiss it:  doorman {}\n",
            warning.title(),
            more.unwrap_or_default(),
            command("dismiss", warning)
        )
    };
    warnings.iter().map(text).collect::<Vec<_>>().join("\n")
}

/// The warnings that someone doesn't want to see again. The file holds only their hashes, because every program of the
/// user can read it.
pub struct Dismissed {
    file: PathBuf,
}

impl Dismissed {
    pub fn new(folder: impl AsRef<Path>) -> Self {
        Self { file: folder.as_ref().join("dismissed") }
    }

    pub fn add(&self, key: &str) -> io::Result<()> {
        let mut lines = self.lines();
        lines.insert(hash(key));
        self.save(&lines)
    }

    fn save(&self, lines: &HashSet<String>) -> io::Result<()> {
        self.file.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(&self.file, lines.iter().map(|line| format!("{line}\n")).collect::<String>())
    }

    /// Takes it back.
    pub(crate) fn remove(&self, key: &str) -> io::Result<()> {
        let mut lines = self.lines();
        if lines.remove(&hash(key)) { self.save(&lines) } else { Ok(()) }
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.lines().contains(&hash(key))
    }

    pub fn leave_out(&self, mut warnings: Vec<Warning>) -> Vec<Warning> {
        let lines = self.lines();
        warnings.retain(|warning| !lines.contains(&hash(&warning.key())));
        warnings
    }

    pub fn forget(&self) -> io::Result<()> {
        delete(&self.file)
    }

    fn lines(&self) -> HashSet<String> {
        fs::read_to_string(&self.file).unwrap_or_default().lines().map(str::to_string).collect()
    }
}
