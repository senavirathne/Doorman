//! The file of a state. People and AIs can read it. Its first line says where it comes from. Each part has a heading, with
//! its lines below that. The last line says that nothing is missing.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use super::{FILES, Snapshot};
use crate::profiles::Chosen;
use crate::{AiApps, ListsInUse, LogLimit, Moment, OwnList, ProfileName, Rules, StreamingSites, VERSION};

const START: &str = "Saved by Doorman ";
const NOTE: &str = "\
# Rules, profiles, lists and settings. They show which apps and sites you use, so keep this file private.
# To load it, click “Load from a file…” in Doorman’s settings, or type “doorman import <file>” in a terminal.
";
const INDENT: &str = "    ";
const END: &str = "end";

/// Whether someone can load it. It can still have a mistake.
pub(crate) fn is_saved_state(text: &str) -> bool {
    source(text).is_some()
}

/// The version of Doorman that has saved it, and when. None if it is another kind of text.
pub(super) fn source(text: &str) -> Option<(&str, Moment)> {
    let (version, saved) = text.trim_start().lines().next()?.strip_prefix(START)?.split_once(" on ")?;
    Some((version, saved.trim().parse().ok()?))
}

/// A heading, with the number of its line, and the text below it.
struct Part<'a> {
    number: usize,
    heading: &'a str,
    text: String,
}

impl fmt::Display for Snapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { saved, version, chosen, profiles, files, lists, settings } = self;
        let off = if chosen.is_off { "off\n" } else { "" };
        write!(formatter, "{START}{version} on {saved}\n{NOTE}\nuse {}\n{off}", chosen.profile)?;
        let settings = settings.map(|settings| ("settings".to_string(), settings.to_string()));
        let profiles = profiles.iter().map(|(name, text)| (format!("profile {name}"), text));
        let files = files.iter().map(|(name, text)| (name.to_string(), text));
        let lists = lists.iter().map(|(name, text)| (format!("list {name}"), text));
        let settings = settings.iter().map(|(name, text)| (name.clone(), text));
        for (heading, text) in profiles.chain(files).chain(lists).chain(settings) {
            writeln!(formatter, "\n{heading}")?;
            for line in text.trim_end().lines() {
                writeln!(formatter, "{}{line}", if line.is_empty() { "" } else { INDENT })?;
            }
        }
        writeln!(formatter, "\n{END}")
    }
}

/// An error says to people what the file is instead, or what is wrong with it.
impl FromStr for Snapshot {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let Some((version, saved)) = source(text) else {
            let is_list = OwnList::from(text).lines().any(|line| !line.text.contains(',')); // no table of connections
            return Err(if is_list {
                "This is a block list, not a saved state of Doorman. Import it under Blocklists, or in a terminal with \
                 “doorman import-blocklist <name> <file>”."
            } else {
                "This isn’t a saved state of Doorman. Use a file from “Save to a file…” or “doorman export”."
            }
            .to_string());
        };
        let parts = parts(text);
        if parts.last().is_none_or(|part| part.heading != END) {
            return Err("This file isn’t complete, because its end is missing.".to_string());
        }
        read(parts, version, saved).map_err(|mistake| match order(version) > order(VERSION) {
            true => {
                format!("This file is from Doorman {version}, and this is Doorman {VERSION}. Update Doorman first.")
            }
            false => format!("This file is damaged. {mistake}"),
        })
    }
}

/// What has no heading, such as the notes at the start, is an empty line, so that the numbers of the lines stay right.
fn parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::<Part>::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with([' ', '\t', '#']) {
            if let Some(part) = parts.last_mut() {
                let content = if line.starts_with('#') { "" } else { line };
                part.text += content.strip_prefix(INDENT).unwrap_or(content.trim_start());
                part.text += "\n";
            }
        } else {
            parts.push(Part { number: index + 1, heading: line.trim_end(), text: String::new() });
        }
    }
    for part in &mut parts {
        let length = part.text.trim_end().len();
        part.text.truncate(length + usize::from(length > 0)); // with the end of the last line
    }
    parts
}

/// The first part is where it comes from, and the last one its end.
fn read(parts: Vec<Part>, version: &str, saved: Moment) -> Result<Snapshot, String> {
    let (mut profiles, mut files, mut lists) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    let (mut in_use, mut is_off, mut settings) = (None, false, None);
    let count = parts.len();
    for Part { number, heading, text } in parts.into_iter().take(count - 1).skip(1) {
        let wrong = |mistake: String| format!("Line {number}: {mistake}");
        let twice = || wrong(format!("“{heading}” is there twice"));
        let no_name = |name: &str, what: &str| wrong(format!("“{name}” can’t be the name of a {what}"));
        let is_new = match heading.split_once(' ').unwrap_or((heading, "")) {
            ("use", name) => {
                in_use.replace(name.parse::<ProfileName>().map_err(|_| no_name(name, "profile"))?).is_none()
            }
            ("off", "") => !std::mem::replace(&mut is_off, true),
            ("profile", name) => {
                check_rules(&text, number)?;
                profiles.insert(name.parse().map_err(|_| no_name(name, "profile"))?, text).is_none()
            }
            ("list", name) => lists.insert(name.parse().map_err(|_| no_name(name, "list"))?, text).is_none(),
            ("settings", "") => settings.replace(text.as_str().into()).is_none(),
            _ => {
                let unknown = || wrong(format!("Doorman doesn’t know “{heading}”"));
                let name = FILES.into_iter().find(|name| *name == heading).ok_or_else(unknown)?;
                check_file(name, &text, number)?;
                files.insert(name, text).is_none()
            }
        };
        if !is_new {
            return Err(twice());
        }
    }
    let profile = in_use.ok_or("It doesn’t say which profile is in use")?;
    if !profiles.contains_key(&profile) {
        return Err(format!("It has no profile {profile}, although that is in use"));
    }
    let (version, chosen) = (version.to_string(), Chosen { profile, is_off });
    Ok(Snapshot { saved, version, chosen, profiles, files, lists, settings })
}

fn check_rules(text: &str, heading: usize) -> Result<(), String> {
    let mistake = text.parse::<Rules>().err();
    mistake.map_or(Ok(()), |mut mistake| {
        mistake.number += heading;
        Err(mistake.to_string().replacen('l', "L", 1))
    })
}

fn check_file(name: &str, text: &str, heading: usize) -> Result<(), String> {
    match name {
        "ai-apps" => AiApps::list_in(text).map(drop),
        "blocklists" => ListsInUse::known_in(text).map(drop),
        "keep-log" => LogLimit::load_from(text).map(drop),
        "streaming-sites" => StreamingSites::list_in(text).map(drop),
        "strict" if text.trim() == "on" => Ok(()),
        "strict" => Err(format!("“{}” isn’t the word on", text.trim())),
        _ => check_rules(text, heading),
    }
}

/// By which versions follow each other. A beta such as `0.8.0-beta.4` comes before `0.8.0`.
fn order(version: &str) -> (Vec<u32>, bool, u32) {
    let (release, beta) = version.split_once("-beta.").unwrap_or((version, ""));
    let release = release.split('.').map(|number| number.parse().unwrap_or_default()).collect();
    (release, beta.is_empty(), beta.parse().unwrap_or_default())
}
