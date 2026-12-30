//! Lists that someone has written, or had an AI write.

use std::fmt;
use std::sync::LazyLock;

use super::Blocklist;
use super::entry::{Entry, Mistake, entries, split_comment};
use crate::ListName;
use crate::words::{OS, for_this_system};

/// Explains the format by an example.
pub static LIST_FORMAT: LazyLock<String> = LazyLock::new(|| for_this_system(include_str!("format.txt")).into_owned());

/// Has an AI answer with a list in this format.
pub fn format_for_ai() -> String {
    format!(
        "A block list is a code block in the format of Doorman, my firewall. This example explains it:\n\n\
        ```\n{}```\n\n\
        Give the list a name, and each entry a comment that says what it is. If a program needs other hosts of the \
        same domain, name the host rather than the domain. Leave out what {OS}, its updates or the main purpose of a \
        program needs. For https, name only the host, because encryption hides the rest of the address. Say after the \
        list what could stop working.",
        *LIST_FORMAT
    )
}

/// A list without the lines that Doorman can't use.
#[derive(Clone, Debug, Default)]
pub struct OwnList {
    /// From a comment such as `# Name: Ads and trackers`. None if that can't be the name of a file.
    pub name: Option<ListName>,
    parts: Vec<Part>,
    /// The number and text of each line that Doorman can't use, and why.
    pub mistakes: Vec<(usize, String, Mistake)>,
}

#[derive(Clone, Debug)]
enum Part {
    Line(Line),
    /// A comment or a blank line.
    Note(String),
}

/// A line that blocks something.
#[derive(Clone, Debug)]
pub struct Line {
    /// Its place in the text that the list comes from.
    pub number: usize,
    pub text: String,
    /// The comment behind it, or else the last one above it.
    pub comment: String,
    pub entries: Vec<Entry>,
    /// With its own comment.
    whole: String,
}

impl OwnList {
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.parts.iter().filter_map(|part| if let Part::Line(line) = part { Some(line) } else { None })
    }

    pub fn remove_line(&mut self, number: usize) {
        self.parts.retain(|part| !matches!(part, Part::Line(line) if line.number == number));
    }

    /// What it blocks.
    pub fn entries(&self) -> Blocklist {
        self.lines().flat_map(|line| line.entries.clone()).collect()
    }
}

impl From<&str> for OwnList {
    /// Reads a list on its own, or the answer of an AI, where it is in a code block.
    fn from(text: &str) -> Self {
        let mut list = Self::default();
        let mut heading = "";
        for (number, line) in code(text) {
            let (content, comment) = split_comment(line);
            if let Some(name) = comment.strip_prefix("Name:").filter(|_| content.is_empty()) {
                list.name = name.parse().ok();
                continue;
            }
            if content.is_empty() {
                heading = comment;
                list.parts.push(Part::Note(line.trim().to_string()));
                continue;
            }
            match entries(content) {
                Ok(entries) => list.parts.push(Part::Line(Line {
                    number,
                    text: content.to_string(),
                    comment: if comment.is_empty() { heading } else { comment }.to_string(),
                    entries,
                    whole: line.trim().to_string(),
                })),
                Err(mistake) => list.mistakes.push((number, content.to_string(), mistake)),
            }
        }
        list
    }
}

/// The lines in the code blocks, or all lines if there are none. Each has its number.
fn code(text: &str) -> Vec<(usize, &str)> {
    let is_fence = |line: &str| line.trim_start().starts_with("```");
    let has_blocks = text.lines().any(is_fence);
    let mut is_inside = !has_blocks;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if is_fence(line) {
            is_inside = !is_inside;
        } else if is_inside {
            lines.push((index + 1, line));
        }
    }
    lines
}

/// The text of the list's file.
impl fmt::Display for OwnList {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.name.iter().try_for_each(|name| writeln!(formatter, "# Name: {name}"))?;
        self.parts.iter().try_for_each(|part| match part {
            Part::Line(line) => writeln!(formatter, "{}", line.whole),
            Part::Note(text) => writeln!(formatter, "{text}"),
        })
    }
}
