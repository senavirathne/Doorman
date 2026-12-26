//! Names that come from apps. They end up in alerts and in the rules file, which holds one rule per
//! line, so they are checked once, here, and can't hold a line break.

use std::error::Error;
use std::fmt;
use std::fs;
use std::net::Ipv4Addr;
use std::str::FromStr;

use crate::Purpose;
use crate::site::domain_of;

/// The text isn't what it was read as. Whoever has read it knows best what to say about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;

impl fmt::Display for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("Doorman can’t read this")
    }
}

impl Error for Invalid {}

const VERSIONS: &str = "/versions";

/// The full path of a program, an app bundle or a folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppPath(String);

impl AppPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Follows symbolic links.
    pub(crate) fn real(self) -> Self {
        let target = fs::canonicalize(&self.0).ok().and_then(|target| target.to_str()?.parse().ok());
        target.unwrap_or(self)
    }

    /// Whether nothing is there. If Doorman may not look, it doesn't say so.
    pub(crate) fn is_missing(&self) -> bool {
        matches!(fs::exists(&self.0), Ok(false))
    }

    /// The outermost app bundle around a program, or the program itself. An app's helpers count as the app, and so do its
    /// versions if each has a file of its own, such as `claude/versions/2.1.355`.
    pub fn bundle(&self) -> Self {
        Self(self.bundle_path().to_string())
    }

    /// What people call the app.
    pub fn name(&self) -> &str {
        let bundle = self.bundle_path();
        let file = bundle.strip_suffix(VERSIONS).unwrap_or(bundle).rsplit('/').next().unwrap_or_default();
        file.strip_suffix(".app").unwrap_or(file)
    }

    /// Whether it is one of the many background programs that nobody has installed or opened.
    pub(crate) fn is_part_of_macos(&self) -> bool {
        let folders = ["/System", "/usr/libexec", "/usr/sbin", "/sbin"];
        let is_inside = |folder: &str| self.0.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'));
        folders.into_iter().any(is_inside) && !self.0.contains("/Applications/")
    }

    fn bundle_path(&self) -> &str {
        if let Some(start) = self.0.find(".app/") {
            return &self.0[..start + ".app".len()];
        }
        let is_version = |file: &str| file.contains('.') && file.chars().all(|c| c.is_ascii_digit() || c == '.');
        match self.0.rsplit_once('/') {
            Some((folder, file)) if folder.ends_with(VERSIONS) && is_version(file) => folder,
            _ => &self.0,
        }
    }

    pub fn contains(&self, other: &Self) -> bool {
        other.0.strip_prefix(&self.0).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

impl FromStr for AppPath {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let path = text.strip_suffix('/').unwrap_or(text);
        if path.starts_with('/') && !path.contains(char::is_control) {
            Ok(Self(path.to_string()))
        } else {
            Err(Invalid)
        }
    }
}

impl fmt::Display for AppPath {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The name of a profile. It is also the name of a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileName(String);

impl FromStr for ProfileName {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        file_name(text).map(Self)
    }
}

fn file_name(text: &str) -> Result<String, Invalid> {
    let name = text.trim();
    let is_file_name = !name.is_empty() && !name.starts_with('.') && name.chars().count() <= 64;
    if is_file_name && !name.contains(|letter: char| letter.is_control() || matches!(letter, '/' | ':')) {
        Ok(name.to_string())
    } else {
        Err(Invalid)
    }
}

/// The name of an imported blocklist. It is also the name of a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListName(String);

impl FromStr for ListName {
    type Err = Invalid;

    /// Where the names of lists are, a `#` starts a comment, and the name of a purpose stands for Doorman's own list.
    fn from_str(text: &str) -> Result<Self, Invalid> {
        let name = file_name(text)?;
        if name.starts_with('#') || name.parse::<Purpose>().is_ok() { Err(Invalid) } else { Ok(Self(name)) }
    }
}

impl fmt::Display for ListName {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The name of a proxy, such as `work`. In a line, the path of an app follows, which can hold spaces.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProxyName(String);

impl ProxyName {
    /// Stands for a direct connection.
    pub(crate) const NONE: &str = "none";
}

impl FromStr for ProxyName {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let is_name = text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
        let is_name = is_name && (1..=30).contains(&text.len()) && text != Self::NONE;
        if is_name { Ok(Self(text.to_string())) } else { Err(Invalid) }
    }
}

impl fmt::Display for ProxyName {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The name of a streaming site, such as `Prime Video`. Behind an address, it ends the line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SiteName(String);

impl FromStr for SiteName {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let name = text.trim();
        let is_name = !name.is_empty() && !name.contains(char::is_control) && name.chars().count() <= 64;
        if is_name && !name.starts_with('#') { Ok(Self(name.to_string())) } else { Err(Invalid) }
    }
}

impl fmt::Display for SiteName {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Display for ProfileName {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A host name in lower case, such as `example.com`. An IP address isn't one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hostname(String);

impl Hostname {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether there can be such a host. Nobody can register a domain with a hyphen at the edge, or an ending of digits,
    /// as in a mistyped IP address. Below a domain, names such as `foo-.example.com` exist.
    pub(crate) fn can_exist(&self) -> bool {
        let is_number = |label: &str| label.bytes().all(|byte| byte.is_ascii_digit());
        let has_loose_hyphen = |label: &str| label.starts_with('-') || label.ends_with('-');
        !self.0.rsplit('.').next().is_some_and(is_number) && !domain_of(self).split('.').any(has_loose_hyphen)
    }

    /// Whether this is `domain` or a name below it.
    pub fn is_within(&self, domain: &Self) -> bool {
        self.0.strip_suffix(&domain.0).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    }
}

impl FromStr for Hostname {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let name = text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase();
        let is_label = |label: &str| {
            !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        };
        let is_name = name.len() <= 253 && name.split('.').all(is_label) && name.parse::<Ipv4Addr>().is_err();
        if is_name { Ok(Self(name)) } else { Err(Invalid) }
    }
}

impl fmt::Display for Hostname {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
