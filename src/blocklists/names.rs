//! Host names in little memory. Public lists have hundreds of thousands.

use std::cmp::Ordering;

use crate::Hostname;

/// One text with a name on each line, in order.
#[derive(Clone, Debug, Default)]
pub(super) struct Names {
    text: String,
    count: usize,
}

impl Names {
    pub(super) fn len(&self) -> usize {
        self.count
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.text.lines()
    }

    /// Halves the part that can have the name until nothing is left.
    pub(super) fn contains(&self, name: &str) -> bool {
        let mut part = self.text.as_str();
        while !part.is_empty() {
            let start = part[..part.len() / 2].rfind('\n').map_or(0, |end| end + 1);
            let (middle, after) = part[start..].split_once('\n').expect("each name ends its line");
            part = match name.cmp(middle) {
                Ordering::Less => &part[..start],
                Ordering::Equal => return true,
                Ordering::Greater => after,
            };
        }
        false
    }
}

impl FromIterator<Hostname> for Names {
    fn from_iter<Iter: IntoIterator<Item = Hostname>>(names: Iter) -> Self {
        let mut names: Vec<Hostname> = names.into_iter().collect();
        names.sort_unstable();
        names.dedup();
        let mut text = String::with_capacity(names.iter().map(|name| name.as_str().len() + 1).sum());
        names.iter().flat_map(|name| [name.as_str(), "\n"]).for_each(|part| text.push_str(part));
        Self { text, count: names.len() }
    }
}
