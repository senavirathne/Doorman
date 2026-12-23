//! Which version of a public list Doorman has, and what its authors have changed. That shows whether somebody still
//! looks after the list.

use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

use super::entry::split_comment;
use crate::{Day, Invalid, Moment};

/// Where authors say when they changed the list.
const LINES_OF_HEADER: usize = 40;

/// How many lines a new version has added and removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub added: usize,
    pub removed: usize,
}

/// In the first line of a copy, such as `2026-12-22 14:03:11 "e5b0"`, with the day and the difference behind tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Version {
    /// When the server last confirmed or sent it.
    pub(super) updated: Moment,
    /// The server's name for it.
    pub(super) tag: Option<String>,
    /// When its authors last changed what is on the list.
    pub(super) changed: Option<Day>,
    /// None for the first version that Doorman has got.
    pub(super) difference: Option<Difference>,
}

impl Version {
    /// Of a text that has just come from the server. If only its date is new, nobody has changed the list.
    pub(super) fn new(text: &str, tag: Option<String>, now: Moment, before: Option<(&Self, &str)>) -> Self {
        let new = Self { updated: now, tag, changed: day_of(text), difference: None };
        let Some((before, old_text)) = before else { return new };
        let difference = Difference::between(old_text, text);
        if difference == Difference::default() {
            return Self { changed: before.changed, difference: before.difference, ..new };
        }
        Self { changed: new.changed.or(Some(now.day)), difference: Some(difference), ..new }
    }
}

impl Difference {
    fn between(old: &str, new: &str) -> Self {
        fn lines(text: &str) -> HashSet<&str> {
            text.lines().map(|line| split_comment(line).0).filter(|line| !line.is_empty()).collect()
        }
        let (old, new) = (lines(old), lines(new));
        Self { added: new.difference(&old).count(), removed: old.difference(&new).count() }
    }
}

/// The day in the comments at the start of a list, such as `# Last modified: 23 Dec 2026 07:49 UTC`.
pub(super) fn day_of(text: &str) -> Option<Day> {
    let comments = text.lines().take(LINES_OF_HEADER).map(|line| split_comment(line).1.to_ascii_lowercase());
    let has_day = |comment: &String| ["date", "modified"].iter().any(|word| comment.contains(word));
    comments.filter(has_day).find_map(|comment| day_in(&comment))
}

/// Written like `2026-12-23T07:49:00Z`, `23 dec 2026`, `december 23, 2026` or `wed dec 23 07:49:00 utc 2026`.
fn day_in(comment: &str) -> Option<Day> {
    let words = || comment.split([' ', ',']);
    let number = |least: u16, most: u16| {
        words().filter_map(|word| word.parse().ok()).find(|number| (least..=most).contains(number))
    };
    let month = |word: &str| {
        let name = |month| Day { year: 2000, month, day: 1 }.month_name().to_ascii_lowercase();
        (1..=12).find(|month| word.len() >= 3 && name(*month).starts_with(word))
    };
    let with_numbers = words().find_map(|word| word.get(..10)?.parse().ok());
    with_numbers.or_else(|| {
        let (year, month, day) = (number(2000, 2999)?, words().find_map(month)?, number(1, 31)?);
        format!("{year}-{month:02}-{day:02}").parse().ok()
    })
}

impl FromStr for Difference {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (added, removed) = text.split_once(' ').ok_or(Invalid)?;
        let number = |text: &str| text.parse().map_err(|_| Invalid);
        Ok(Self { added: number(added)?, removed: number(removed)? })
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}", self.added, self.removed)
    }
}

impl FromStr for Version {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let mut parts = text.split('\t');
        let mut words = parts.next().ok_or(Invalid)?.splitn(3, ' ');
        let updated = format!("{} {}", words.next().ok_or(Invalid)?, words.next().ok_or(Invalid)?).parse()?;
        let tag = words.next().filter(|tag| !tag.is_empty()).map(str::to_string);
        let changed = parts.next().and_then(|day| day.parse().ok());
        let difference = parts.next().and_then(|difference| difference.parse().ok());
        Ok(Self { updated, tag, changed, difference })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{} {}\t", self.updated, self.tag.as_deref().unwrap_or_default())?;
        self.changed.iter().try_for_each(|day| write!(formatter, "{day}"))?;
        formatter.write_str("\t")?;
        self.difference.iter().try_for_each(|difference| write!(formatter, "{difference}"))
    }
}
