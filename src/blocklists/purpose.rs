//! The blocklists that come with Doorman, one for each purpose. Each comes from a group of public lists, which people
//! can choose from.

use std::fmt;
use std::str::FromStr;

use crate::Invalid;

/// What a blocklist is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    Ads,
    Scams,
    Gambling,
    AdultSites,
    SocialNetworks,
    Piracy,
    FakeNews,
}

/// One of the public lists for a purpose.
#[derive(Debug)]
pub struct PublicList {
    pub name: &'static str,
    pub address: &'static str,
    /// In use until someone chooses others.
    pub is_usual: bool,
}

const fn usual(name: &'static str, address: &'static str) -> PublicList {
    PublicList { name, address, is_usual: true }
}

const fn other(name: &'static str, address: &'static str) -> PublicList {
    PublicList { name, address, is_usual: false }
}

/// The project's list of trackers has a host that Apple's own apps need.
const ADS: &[PublicList] = &[
    usual("hBlock", "https://hblock.molinero.dev/hosts"),
    usual("HaGeZi Pro", "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/pro-onlydomains.txt"),
    usual("OISD big", "https://raw.githubusercontent.com/sjhgvr/oisd/main/domainswild2_big.txt"),
    usual("1Hosts Lite", "https://raw.githubusercontent.com/badmojr/1Hosts/master/Lite/domains.wildcards"),
    usual("Block List Project: Ads", "https://raw.githubusercontent.com/blocklistproject/Lists/master/ads.txt"),
    other(
        "Block List Project: Tracking",
        "https://raw.githubusercontent.com/blocklistproject/Lists/master/tracking.txt",
    ),
    other("StevenBlack", "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts"),
];

const SCAMS: &[PublicList] = &[
    usual(
        "HaGeZi Threat Intelligence Feeds",
        "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/tif.medium-onlydomains.txt",
    ),
    usual("HaGeZi Fake", "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/fake-onlydomains.txt"),
    usual(
        "Block List Project: Phishing",
        "https://raw.githubusercontent.com/blocklistproject/Lists/master/phishing.txt",
    ),
    usual("Block List Project: Scam", "https://raw.githubusercontent.com/blocklistproject/Lists/master/scam.txt"),
    usual(
        "Block List Project: Ransomware",
        "https://raw.githubusercontent.com/blocklistproject/Lists/master/ransomware.txt",
    ),
];

const GAMBLING: &[PublicList] = &[
    usual(
        "HaGeZi Gambling",
        "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/gambling.medium-onlydomains.txt",
    ),
    usual(
        "Block List Project: Gambling",
        "https://raw.githubusercontent.com/blocklistproject/Lists/master/gambling.txt",
    ),
    other(
        "StevenBlack: Gambling",
        "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/gambling-only/hosts",
    ),
];

const ADULT_SITES: &[PublicList] = &[
    usual("HaGeZi NSFW", "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/nsfw-onlydomains.txt"),
    usual("OISD NSFW", "https://raw.githubusercontent.com/sjhgvr/oisd/main/domainswild2_nsfw.txt"),
    other("Block List Project: Porn", "https://raw.githubusercontent.com/blocklistproject/Lists/master/porn.txt"),
    other("StevenBlack: Porn", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/porn-only/hosts"),
];

/// The others also have WhatsApp, which people need more often than they think of it.
const SOCIAL_NETWORKS: &[PublicList] = &[
    usual(
        "HaGeZi Social",
        "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/social-onlydomains.txt",
    ),
    other(
        "Block List Project: Facebook and WhatsApp",
        "https://raw.githubusercontent.com/blocklistproject/Lists/master/facebook.txt",
    ),
    other("Block List Project: TikTok", "https://raw.githubusercontent.com/blocklistproject/Lists/master/tiktok.txt"),
    other(
        "StevenBlack: Social",
        "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/social-only/hosts",
    ),
];

const PIRACY: &[PublicList] = &[
    usual(
        "HaGeZi Anti-Piracy",
        "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/anti.piracy-onlydomains.txt",
    ),
    usual("Block List Project: Piracy", "https://raw.githubusercontent.com/blocklistproject/Lists/master/piracy.txt"),
    usual("Block List Project: Torrent", "https://raw.githubusercontent.com/blocklistproject/Lists/master/torrent.txt"),
];

const FAKE_NEWS: &[PublicList] = &[usual(
    "StevenBlack: Fake news",
    "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/fakenews-only/hosts",
)];

impl Purpose {
    pub const ALL: [Self; 7] =
        [Self::Ads, Self::Scams, Self::Gambling, Self::AdultSites, Self::SocialNetworks, Self::Piracy, Self::FakeNews];

    pub fn lists(self) -> &'static [PublicList] {
        match self {
            Self::Ads => ADS,
            Self::Scams => SCAMS,
            Self::Gambling => GAMBLING,
            Self::AdultSites => ADULT_SITES,
            Self::SocialNetworks => SOCIAL_NETWORKS,
            Self::Piracy => PIRACY,
            Self::FakeNews => FAKE_NEWS,
        }
    }

    /// The purpose that has the list at this address, and the list.
    pub(super) fn of(address: &str) -> Option<(Self, &'static PublicList)> {
        let list = |purpose: Self| Some((purpose, purpose.lists().iter().find(|list| list.address == address)?));
        Self::ALL.into_iter().find_map(list)
    }

    fn title(self) -> &'static str {
        match self {
            Self::Ads => "Ads, trackers and malware",
            Self::Scams => "Phishing and scams",
            Self::Gambling => "Gambling",
            Self::AdultSites => "Adult sites",
            Self::SocialNetworks => "Social networks",
            Self::Piracy => "Piracy",
            Self::FakeNews => "Fake news",
        }
    }
}

impl FromStr for Purpose {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        Self::ALL.into_iter().find(|purpose| purpose.title().eq_ignore_ascii_case(text)).ok_or(Invalid)
    }
}

impl fmt::Display for Purpose {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self.title())
    }
}
