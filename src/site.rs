//! The sites that hosts belong to, as people know them: `static.xx.fbcdn.net` is a part of Facebook.

use std::collections::HashMap;
use std::iter;
use std::sync::LazyLock;

use crate::{Hostname, Pattern};

/// A site that people know, or else a domain.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Site {
    pub name: String,
    /// The host that has its icon.
    pub home: Hostname,
}

/// Each line has a site's name, its home, and what belongs to it: hosts with everything below them, and patterns.
const TABLE: &str = include_str!("sites.tsv");

/// The name and the home of a site.
type Known = (&'static str, &'static str);

static HOSTS: LazyLock<HashMap<&str, Known>> =
    LazyLock::new(|| table().filter(|(host, _)| !host.contains('*')).collect());
static PATTERNS: LazyLock<Vec<(Pattern, Known)>> = LazyLock::new(|| {
    table().filter(|(host, _)| host.contains('*')).map(|(host, site)| (Pattern::new(host), site)).collect()
});

fn table() -> impl Iterator<Item = (&'static str, Known)> {
    TABLE.lines().flat_map(|line| {
        let mut parts = line.split('\t');
        let mut part = || parts.next().expect("three columns");
        let (site, hosts) = ((part(), part()), part());
        hosts.split(' ').map(move |host| (host, site))
    })
}

impl Site {
    pub fn of(host: &Hostname) -> Self {
        let name = host.as_str();
        let pattern = PATTERNS.iter().find(|(pattern, _)| pattern.matches(name)).map(|(_, site)| *site);
        // The host itself, and then each domain that it is in
        let mut domains = iter::successors(Some(name), |name| Some(name.split_once('.')?.1));
        let known = pattern.or_else(|| domains.find_map(|domain| HOSTS.get(domain).copied()));
        let domain = domain_of(host);
        let (name, home) = match known.or_else(|| is_google_abroad(domain).then(|| HOSTS["google.com"])) {
            Some(site) => site,
            None => (domain, domain),
        };
        Self { name: name.to_string(), home: home.parse().unwrap_or_else(|_| host.clone()) }
    }

    /// Such as `YouTube`, whatever the case.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let (_, (name, home)) = table().find(|(_, (other, _))| other.eq_ignore_ascii_case(name))?;
        Some(Self { name: name.to_string(), home: home.parse().ok()? })
    }

    /// Whether someone who types this name wants all of it. `m.facebook.com` is Facebook, but `video.example.com` is only
    /// a part of `example.com`.
    pub(crate) fn is_meant_by(&self, name: &Hostname) -> bool {
        let is_known = self.name != self.home.as_str();
        if is_known {
            domain_of(name) == domain_of(&self.home)
        } else {
            psl::domain_str(name.as_str()) == Some(name.as_str())
        }
    }

    /// What a rule calls it, such as `facebook.com`.
    pub(crate) fn address(&self) -> &str {
        let home = self.home.as_str();
        let is_this = |host: &&str| host.parse().is_ok_and(|host| Self::of(&host) == *self);
        home.strip_prefix("www.").filter(is_this).unwrap_or(home)
    }
}

/// What someone has registered, such as `fbcdn.net` for `static.xx.fbcdn.net`.
pub(crate) fn domain_of(host: &Hostname) -> &str {
    psl::domain_str(host.as_str()).unwrap_or(host.as_str())
}

/// The pages at `www.example.com` load the rest from other hosts of `example.com`. In `www.gov.uk`, it belongs to the name.
pub(crate) fn without_www(host: Hostname) -> Hostname {
    let rest = host.as_str().strip_prefix("www.").filter(|rest| rest.len() >= domain_of(&host).len());
    rest.and_then(|rest| rest.parse().ok()).unwrap_or(host)
}

/// Google has a domain in almost every country, such as `google.lk` and `google.co.uk`.
fn is_google_abroad(domain: &str) -> bool {
    let suffix = domain.strip_prefix("google.").unwrap_or_default();
    let country = suffix.strip_prefix("co.").or(suffix.strip_prefix("com.")).unwrap_or(suffix);
    country.len() == 2 && country != "co"
}
