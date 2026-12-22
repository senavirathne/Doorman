//! Text with stars, each of which stands for any characters, or none.

use std::fmt;

/// Such as `ads*.example.com` or `/banner/*`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pattern(String);

impl Pattern {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, text: &str) -> bool {
        let Some((start, others)) = self.0.split_once('*') else { return self.0 == text };
        let Some(mut rest) = text.strip_prefix(start) else { return false };
        let (middle, end) = others.rsplit_once('*').unwrap_or(("", others));
        for part in middle.split('*') {
            let Some(found) = rest.find(part) else { return false };
            rest = &rest[found + part.len()..];
        }
        rest.ends_with(end)
    }

    /// How many characters it names.
    pub(crate) fn specificity(&self) -> usize {
        self.0.len() - self.0.matches('*').count()
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
