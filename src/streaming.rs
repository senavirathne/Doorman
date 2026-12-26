//! The sites that stream videos, and the addresses that the videos come from. Such sites choose the quality by the
//! speed they get, so a speed limit makes them use less data.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::files::{read_if_there, replace};
use crate::{Destination, Host, Hostname, Invalid, Site, SiteName, blocklists, site};

/// Doorman's own list. Where pictures come from the same address, such as on Instagram, they are slower too.
const KNOWN: [(&str, &[&str]); 18] = [
    ("YouTube", &["*.googlevideo.com"]),
    ("Facebook", &["video*.fbcdn.net"]),
    ("Instagram", &["*.cdninstagram.com", "instagram*.fbcdn.net"]),
    ("TikTok", &["v*.tiktok.com", "v*.tiktokcdn*.com", "pull*.tiktokcdn*.com", "*.ttlivecdn.com"]),
    ("X", &["video*.twimg.com"]),
    ("Netflix", &["*.nflxvideo.net"]),
    ("Prime Video", &["*.aiv-cdn.net", "*.aiv-delivery.net", "*.pv-cdn.net"]),
    ("Disney+", &["*.media.dssott.com"]),
    ("Hotstar", &["*.hotstar.com", "*.hotstar-cdn.net"]),
    ("HBO Max", &["*.h264.io", "*.hbomaxcdn.com"]),
    ("Hulu", &["*.hulustream.com"]),
    ("Apple TV", &["vod*.tv.apple.com", "hls*.itunes.apple.com"]),
    ("Twitch", &["*.ttvnw.net", "*.live-video.net"]),
    ("Vimeo", &["*.vimeocdn.com", "*vod-adaptive.akamaized.net"]),
    ("Dailymotion", &["*.dmcdn.net"]),
    ("Bilibili", &["*.bilivideo.com", "*.bilivideo.cn", "*.bilivideo.net"]),
    ("Reddit", &["v.redd.it", "packaged-media.redd.it"]),
    ("Pinterest", &["v*.pinimg.com"]),
];

/// What an address has to have used before Doorman mentions it.
const A_LOT: u64 = 10_000_000;

/// Where a site's videos come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamingAddress {
    pub site: SiteName,
    pub host: Host,
    /// Whether the speed for streaming sites applies to it.
    pub is_on: bool,
    /// Whether someone has added it to Doorman's own list, and can delete it again.
    pub is_added: bool,
}

/// Where a lot of data comes from, although it isn't on the list. The servers of a site have numbers, and another one can
/// answer the next time, so one address stands for all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeavyAddress {
    pub site: SiteName,
    pub host: Host,
    pub bytes: u64,
    /// Whether it belongs to a site on the list, or its name is about videos.
    pub is_streaming: bool,
}

/// Doorman's own list, and what people have changed about it. A file has only the changes: the addresses that someone
/// has added, each with the name of its site behind it, and as comments those that are off.
pub struct StreamingSites {
    file: PathBuf,
}

/// Of that file.
enum Line {
    Address {
        host: Host,
        site: SiteName,
        is_on: bool,
    },
    /// Another comment, or nothing.
    Note(String),
}

impl StreamingSites {
    /// The file is next to the rules, such as `/etc/doorman.streaming-sites`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("streaming-sites") }
    }

    /// All addresses. Those of a site are next to each other.
    pub fn list(&self) -> io::Result<Vec<StreamingAddress>> {
        self.lines().map(Self::with)
    }

    /// The same, given the text of the file.
    pub(crate) fn list_in(text: &str) -> Result<Vec<StreamingAddress>, String> {
        Line::all(text).map(Self::with)
    }

    /// Doorman's own list with these changes.
    fn with(lines: Vec<Line>) -> Vec<StreamingAddress> {
        let mut list = known();
        for line in lines {
            let Line::Address { host, site, is_on } = line else { continue };
            if let Some(own) = list.iter_mut().find(|address| address.host == host) {
                own.is_on = is_on;
                continue;
            }
            let last = list.iter().rposition(|address| address.site == site);
            let new = StreamingAddress { site, host, is_on, is_added: true };
            list.insert(last.map_or(list.len(), |last| last + 1), new);
        }
        list
    }

    /// The addresses that are on.
    pub fn hosts(&self) -> io::Result<Vec<Host>> {
        Ok(self.list()?.into_iter().filter(|address| address.is_on).map(|address| address.host).collect())
    }

    /// Adds an address, also to a site that Doorman doesn't know yet. Without one, all of the site's are on again.
    pub fn add(&self, site: &SiteName, host: Option<&Host>) -> io::Result<()> {
        let list = self.list()?;
        let is_same_site = |other: &SiteName| other.to_string().eq_ignore_ascii_case(&site.to_string());
        let known_site = list.iter().map(|address| &address.site).find(|other| is_same_site(other));
        match (host, known_site) {
            (None, None) => {
                let problem = format!("there is no streaming site {site}, so name one of its addresses too");
                Err(io::Error::new(io::ErrorKind::NotFound, problem))
            }
            (Some(host), _) if !list.iter().any(|address| address.host == *host) => {
                let site = known_site.unwrap_or(site).clone();
                let mut lines = self.lines()?;
                lines.push(Line::Address { host: host.clone(), site, is_on: true });
                self.save(&lines)
            }
            _ => self.switch(site, host, true).map(drop),
        }
    }

    /// No longer slows an address down, or without one the whole site. Says whether it was on.
    pub fn remove(&self, site: &SiteName, host: Option<&Host>) -> io::Result<bool> {
        self.switch(site, host, false)
    }

    /// Deletes an address that someone has added. Says whether there was one.
    pub fn delete(&self, site: &SiteName, host: &Host) -> io::Result<bool> {
        let is_added = |address: &StreamingAddress| address.is_added && address.host == *host && address.site == *site;
        if !self.list()?.iter().any(is_added) {
            return Ok(false);
        }
        let mut lines = self.lines()?;
        lines.retain(|line| !line.is_about(host));
        self.save(&lines)?;
        Ok(true)
    }

    /// Goes back to Doorman's own list.
    pub fn reset(&self) -> io::Result<()> {
        self.save(&[])
    }

    /// Says whether that has changed anything.
    fn switch(&self, site: &SiteName, host: Option<&Host>, is_on: bool) -> io::Result<bool> {
        let is_wanted = |address: &StreamingAddress| {
            let is_site = address.site.to_string().eq_ignore_ascii_case(&site.to_string());
            address.is_on != is_on && host.map_or(is_site, |host| address.host == *host)
        };
        let changed: Vec<StreamingAddress> = self.list()?.into_iter().filter(is_wanted).collect();
        let mut lines = self.lines()?;
        for StreamingAddress { site, host, is_added, .. } in &changed {
            let present = lines.iter().position(|line| line.is_about(host));
            let new = Line::Address { host: host.clone(), site: site.clone(), is_on };
            match present {
                Some(at) if is_on && !is_added => drop(lines.remove(at)), // as in Doorman's own list
                Some(at) => lines[at] = new,
                None => lines.push(new),
            }
        }
        self.save(&lines)?;
        Ok(!changed.is_empty())
    }

    fn lines(&self) -> io::Result<Vec<Line>> {
        let named = |mistake| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {mistake}", self.file.display()));
        Line::all(&read_if_there(&self.file)?).map_err(named)
    }

    fn save(&self, lines: &[Line]) -> io::Result<()> {
        replace(&self.file, &lines.iter().map(|line| format!("{line}\n")).collect::<String>())
    }
}

impl Line {
    fn all(text: &str) -> Result<Vec<Self>, String> {
        let parse = |line: &str| {
            let comment = line.trim().strip_prefix('#');
            let (host, site) = comment.unwrap_or(line).trim().split_once(' ')?;
            Some(Self::Address { host: typed_address(host).ok()?, site: site.parse().ok()?, is_on: comment.is_none() })
        };
        let line = |line: &str| match parse(line) {
            Some(address) => Ok(address),
            None if line.trim().is_empty() || line.trim().starts_with('#') => Ok(Self::Note(line.to_string())),
            None => Err(format!("“{}” isn’t an address and the name of its site", line.trim())),
        };
        text.lines().map(line).collect()
    }

    fn is_about(&self, wanted: &Host) -> bool {
        matches!(self, Self::Address { host, .. } if host == wanted)
    }
}

impl fmt::Display for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Address { host, site, is_on: true } => write!(formatter, "{host} {site}"),
            Self::Address { host, site, is_on: false } => write!(formatter, "# {host} {site}"),
            Self::Note(text) => formatter.write_str(text),
        }
    }
}

fn known() -> Vec<StreamingAddress> {
    let address = |(site, host): (&str, &str)| StreamingAddress {
        site: site.parse().expect("a name"),
        host: host.parse().expect("a host"),
        is_on: true,
        is_added: false,
    };
    KNOWN.iter().flat_map(|(site, hosts)| hosts.iter().map(|host| (*site, *host))).map(address).collect()
}

/// The addresses of a site on Doorman's own list, such as of YouTube.
pub(crate) fn hosts_of(site: &str) -> Option<&'static [&'static str]> {
    KNOWN.iter().find(|(name, _)| name.eq_ignore_ascii_case(site)).map(|(_, hosts)| *hosts)
}

/// Without the start of a web address, such as `https://`. A later one belongs to the page.
pub(crate) fn without_scheme(address: &str) -> &str {
    let is_scheme = |start: &str| start.bytes().all(|byte| byte.is_ascii_alphanumeric());
    address.split_once("://").filter(|(start, _)| is_scheme(start)).map_or(address, |(_, rest)| rest)
}

/// Reads what someone has typed or copied, such as `https://video.example.com/watch?v=1`. The names below a host belong
/// to it, and `www.example.com` is another name for `example.com`.
pub fn typed_address(text: &str) -> Result<Host, Invalid> {
    let text = text.trim();
    let rest = without_scheme(text);
    let is_range = matches!(rest.parse(), Ok(Host::Range(_)));
    let host = if is_range { rest } else { rest.split(['/', '?', '#']).next().unwrap_or_default() };
    match blocklists::place(host).ok_or(Invalid)? {
        Host::Site(_) => Err(Invalid),
        Host::Domain(domain) if !domain.as_str().contains('.') => Err(Invalid), // such as *.com
        Host::Domain(domain) if !host.contains('*') => Ok(Host::Domain(site::without_www(domain))),
        host => Ok(host),
    }
}

/// The same for a whole site, such as `site:youtube.com` for `YouTube` and `https://www.youtube.com/watch?v=1`. One that
/// people know stands for all of its hosts, also those with other names.
pub fn typed_site(text: &str) -> Result<Host, Invalid> {
    let text = text.trim();
    if let Some(site) = Site::named(text) {
        return Ok(Host::Site(site));
    }
    if let Ok(Destination { host: host @ Host::Site(_), port: None }) = text.parse() {
        return Ok(host); // as rules have it
    }
    let address = typed_address(text)?;
    match &address {
        Host::Domain(name) if !text.contains('*') => {
            let site = Site::of(name);
            Ok(if site.is_meant_by(name) { Host::Site(site) } else { address })
        }
        _ => Ok(address),
    }
}

/// The one that has used the most comes first.
pub fn heavy_addresses(
    list: &[StreamingAddress],
    used: impl IntoIterator<Item = (Hostname, u64)>,
) -> Vec<HeavyAddress> {
    let mut found = HashMap::<String, HeavyAddress>::new();
    for (name, bytes) in used {
        let is_known = list.iter().any(|address| address.host.has(&name));
        let (Ok(site), false) = (Site::of(&name).name.parse(), is_known) else { continue };
        let host = with_similar_ones(&name);
        let is_streaming = list.iter().any(|address| address.site == site) || is_about_videos(&name);
        let new = HeavyAddress { site, host, bytes: 0, is_streaming };
        found.entry(new.host.to_string()).or_insert(new).bytes += bytes;
    }
    let mut found: Vec<HeavyAddress> = found.into_values().filter(|address| address.bytes >= A_LOT).collect();
    found.sort_by_key(|address| (Reverse(address.bytes), address.host.to_string()));
    found
}

/// Such as `vod-adaptive.akamaized.net` and `cdn.peotv.example`.
fn is_about_videos(host: &Hostname) -> bool {
    let mut words = host.as_str().split(|letter: char| !letter.is_ascii_alphabetic());
    words.any(|word| {
        word.contains("video") || word.contains("stream") || word.ends_with("tv") || ["hls", "vod"].contains(&word)
    })
}

/// Such as `scontent*.fbcdn.net` for `scontent-sin6-1.xx.fbcdn.net`.
fn with_similar_ones(host: &Hostname) -> Host {
    let (name, domain) = (host.as_str(), site::domain_of(host));
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let is_plain = name == domain || name == format!("{letters}.{domain}");
    let pattern = if is_plain || letters.is_empty() { format!("*.{name}") } else { format!("{letters}*.{domain}") };
    pattern.parse().expect("made of a host's name")
}
