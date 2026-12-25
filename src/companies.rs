//! Who is behind a host and what it is for, as far as the companies say so themselves, and who made an app.

use std::collections::HashMap;
use std::fmt::{self, Display};
use std::iter;
use std::str::FromStr;
use std::sync::LazyLock;

use crate::site::domain_of;
use crate::{Hostname, Invalid, Signer, Site};

/// Each line has a company, what the hosts are for, the page on which the company says so or a dash, and the hosts, each
/// with everything below it.
const HOSTS: &str = include_str!("companies.tsv");
/// Each line has a company that makes apps, how the names in its certificates begin, its teams, and its sites as in
/// `sites.tsv`. A dash stands for nothing.
const MAKERS: &str = include_str!("makers.tsv");

/// What a host does for the apps that use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Ads,
    Statistics,
    Errors,
    Features,
    Messages,
    Files,
    SignIn,
    Payments,
    Updates,
    Certificates,
    /// It does what the app is made for.
    Service,
    /// Nothing in particular, because anyone can rent a place there.
    Hosting,
}

/// A host of a company that says what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownHost {
    pub company: &'static str,
    pub role: Role,
    /// The page or the program of the company that names the host. None if only public lists do.
    pub proof: Option<&'static str>,
}

impl KnownHost {
    fn source(&self) -> Source {
        self.proof.map_or(Source::PublicLists, |page| Source::Company(self.company, page))
    }
}

/// Who says what a host is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The company itself, on this page.
    Company(&'static str, &'static str),
    PublicLists,
    /// Nobody, but a word in the host's name does.
    Name,
}

/// Whether the company that made an app owns a host too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    Same(&'static str),
    /// Nobody has written that down, but the name of the app's maker is in the address.
    Probably,
    Other(&'static str),
    /// Anyone can rent a place at this company, so its name doesn't say whose it is.
    Rented(&'static str),
    Unknown,
}

struct Maker {
    company: &'static str,
    names: Vec<&'static str>,
    teams: Vec<&'static str>,
    sites: Vec<&'static str>,
}

static KNOWN: LazyLock<HashMap<&str, KnownHost>> = LazyLock::new(|| KnownHost::all().collect());
static KNOWN_MAKERS: LazyLock<Vec<Maker>> = LazyLock::new(|| MAKERS.lines().map(Maker::of).collect());

impl KnownHost {
    /// Every host with what is known about it.
    pub fn all() -> impl Iterator<Item = (&'static str, Self)> {
        HOSTS.lines().flat_map(|line| {
            let [company, role, proof, hosts] = columns(line);
            let role = role.parse().expect("a role");
            let known = Self { company, role, proof: Some(proof).filter(|proof| *proof != "-") };
            hosts.split(' ').map(move |host| (host, known))
        })
    }

    /// The host itself comes first, and then each domain that it is in.
    pub fn find(host: &Hostname) -> Option<&'static Self> {
        let mut domains = iter::successors(Some(host.as_str()), |name| Some(name.split_once('.')?.1));
        domains.find_map(|domain| KNOWN.get(domain))
    }
}

impl Ownership {
    /// Of a host, compared with whoever has signed the app. Doorman may not know one of them.
    pub fn of(signer: Option<&Signer>, host: Option<&Hostname>) -> Self {
        let Some(host) = host else { return Self::Unknown };
        let signer = signer.unwrap_or(&Signer::Nobody);
        let known = KnownHost::find(host);
        if let Some(KnownHost { role: Role::Hosting, company, .. }) = known {
            return Self::Rented(company);
        }
        let site = || Some(Maker::with_site(&Site::of(host).name)?.company);
        match (known.map(|known| known.company).or_else(site), Maker::behind(signer)) {
            (Some(owner), Some(maker)) if owner == maker.company => Self::Same(owner),
            (Some(owner), _) if name_of(signer).is_some_and(|name| begins_with(name, owner)) => Self::Same(owner),
            (Some(owner), _) => Self::Other(owner),
            (None, _) if name_of(signer).is_some_and(|name| is_in_address(name, host)) => Self::Probably,
            (None, _) => Self::Unknown,
        }
    }
}

impl Ownership {
    /// Whoever has the host. None if nobody has written that down.
    pub fn company(&self) -> Option<&'static str> {
        match self {
            Self::Same(company) | Self::Other(company) => Some(company),
            Self::Probably | Self::Rented(_) | Self::Unknown => None,
        }
    }
}

/// Whose host it is.
impl Display for Ownership {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Same(company) => write!(formatter, "{company}, who made the app too"),
            Self::Probably => formatter.write_str("Probably the maker of the app, whose name is in the address"),
            Self::Other(company) => formatter.write_str(company),
            Self::Rented(company) => write!(formatter, "Someone who rents a place at {company}"),
            Self::Unknown => formatter.write_str("Unknown"),
        }
    }
}

impl Display for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Company(company, page) => write!(formatter, "{company} says so: {page}"),
            Self::PublicLists => formatter.write_str("Only public lists say so."),
            Self::Name => formatter.write_str("Doorman guesses that from the name."),
        }
    }
}

impl Maker {
    fn of(line: &'static str) -> Self {
        let [company, names, teams, sites] = columns(line);
        let list = |text: &'static str| text.split(',').filter(|part| *part != "-").collect();
        Self { company, names: list(names), teams: list(teams), sites: list(sites) }
    }

    fn with_site(site: &str) -> Option<&'static Self> {
        KNOWN_MAKERS.iter().find(|maker| maker.sites.contains(&site))
    }

    /// The team is certain. A name in a certificate is too, because Apple has checked it.
    fn behind(signer: &Signer) -> Option<&'static Self> {
        KNOWN_MAKERS.iter().find(|maker| match signer {
            Signer::Apple => maker.company == "Apple",
            Signer::Developer { name, team } => {
                maker.teams.contains(&team.as_str()) || maker.names.iter().any(|start| begins_with(name, start))
            }
            Signer::Nobody => false,
        })
    }
}

/// Who made an app, for people.
pub(crate) fn maker(signer: Option<&Signer>) -> String {
    match signer {
        Some(Signer::Nobody) => "Unknown, because nobody has signed it".to_string(),
        Some(signer) => signer.to_string(),
        None => "Unknown".to_string(),
    }
}

/// Of a developer. In the App Store, only the team is known.
fn name_of(signer: &Signer) -> Option<&str> {
    match signer {
        Signer::Developer { name, .. } if name != "App Store" => Some(name),
        _ => None,
    }
}

/// Such as `Google LLC` with `Google`, but not `Googol Inc.`.
fn begins_with(name: &str, start: &str) -> bool {
    let (begin, rest) = name.split_at_checked(start.len()).unwrap_or_default();
    begin.eq_ignore_ascii_case(start) && !rest.starts_with(char::is_alphanumeric)
}

/// Such as `Bitwarden Inc.` in `icons.bitwarden.net`. Several companies can have the same short name.
fn is_in_address(name: &str, host: &Hostname) -> bool {
    const SHORTEST: usize = 5;
    let word: String = name.split(' ').next().unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).collect();
    let label = domain_of(host).split('.').next().unwrap_or_default();
    word.len() >= SHORTEST && word.eq_ignore_ascii_case(label)
}

fn columns(line: &'static str) -> [&'static str; 4] {
    line.split('\t').collect::<Vec<_>>().try_into().expect("four columns")
}

impl Role {
    const ALL: [(Self, &str); 12] = [
        (Self::Ads, "ads"),
        (Self::Statistics, "statistics"),
        (Self::Errors, "errors"),
        (Self::Features, "features"),
        (Self::Messages, "messages"),
        (Self::Files, "files"),
        (Self::SignIn, "sign-in"),
        (Self::Payments, "payments"),
        (Self::Updates, "updates"),
        (Self::Certificates, "certificates"),
        (Self::Service, "service"),
        (Self::Hosting, "hosting"),
    ];

    /// Words in names of hosts that say what they are for.
    const WORDS: [(Self, &[&str]); 3] = [
        (Self::Ads, &["ad", "ads", "adserver", "adservice", "adsystem"]),
        (Self::Statistics, &["analytics", "beacon", "metric", "metrics", "pixel", "stats", "telemetry", "tracker"]),
        (Self::Errors, &["crash", "crashes", "crashlytics", "crashreport", "crashreports", "diagnostics", "sentry"]),
    ];

    /// What a host is for, and who says so. A word such as `telemetry` in its name says more than what is known about all
    /// hosts of a company, unless these have such a role anyway.
    pub fn of(host: &Hostname) -> Option<(Self, Source)> {
        let known = KnownHost::find(host).filter(|known| known.role != Self::Hosting);
        let guess = Self::named_by(host).map(|role| (role, Source::Name));
        match known.map(|known| (known.role, known.source())) {
            Some((role, source)) if role.is_optional() || KNOWN.contains_key(host.as_str()) => Some((role, source)),
            known => guess.or(known),
        }
    }

    fn named_by(host: &Hostname) -> Option<Self> {
        let (name, _) = host.as_str().rsplit_once('.')?; // that is a country or the like
        let is_there = |word: &&str| name.split(['.', '-']).any(|part| part == *word);
        Self::WORDS.into_iter().find(|(_, words)| words.iter().any(is_there)).map(|(role, _)| role)
    }

    /// Whether apps work without it.
    pub fn is_optional(self) -> bool {
        matches!(self, Self::Ads | Self::Statistics | Self::Errors)
    }

    /// Whether something stops working without it.
    pub fn is_needed(self) -> bool {
        matches!(self, Self::Files | Self::SignIn | Self::Payments | Self::Updates | Self::Certificates | Self::Service)
    }

    pub fn purpose(self) -> &'static str {
        match self {
            Self::Ads => "Ads, and who has seen them",
            Self::Statistics => "Statistics about how people use apps",
            Self::Errors => "Reports of errors, and of how fast an app is",
            Self::Features => "Switches that turn features of an app on or off",
            Self::Messages => "Messages in the app, such as the chat with its support",
            Self::Files => "Files of the app, such as its pages and pictures",
            Self::SignIn => "Signing in",
            Self::Payments => "Payments and subscriptions",
            Self::Updates => "Updates",
            Self::Certificates => "Whether a certificate is still valid",
            Self::Service => "What the app is made for",
            Self::Hosting => "Anything, because everyone can rent a place there",
        }
    }

    /// What someone notices while it is blocked.
    pub fn loss(self) -> &'static str {
        match self {
            Self::Ads => "Some places in the app can stay empty.",
            Self::Statistics => "Nothing. The company learns less about how you use the app.",
            Self::Errors => "Nothing. The makers of the app learn less about its errors.",
            Self::Features => "The app can lack new features, or start more slowly.",
            Self::Messages => "Some messages in the app can be missing, or the chat with its support.",
            Self::Files => "Pictures or whole parts of the app can be missing.",
            Self::SignIn => "You may not be able to sign in.",
            Self::Payments => "Buying something can fail, or the app doesn’t know what you have paid for.",
            Self::Updates => "The app may not update itself.",
            Self::Certificates => "Your Mac can’t find out whether a certificate has been withdrawn.",
            Self::Service => "The app, or a part of it, may not work.",
            Self::Hosting => "That depends on who has rented it.",
        }
    }
}

impl FromStr for Role {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::ALL.into_iter().find(|(_, name)| *name == text).map(|(role, _)| role).ok_or(Invalid)
    }
}
