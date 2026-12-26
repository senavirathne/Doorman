//! The files that say which lists to use, and those with the lists that someone has imported.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{ListSource, OwnList, Purpose};
use crate::ListName;
use crate::files::{read_if_there, read_text, replace};

/// The lists to use, in a file with an address or a name on each line. The address of a list that is off is a comment.
pub struct ListsInUse {
    file: PathBuf,
}

/// Of that file.
enum Line {
    List {
        source: ListSource,
        is_in_use: bool,
    },
    /// Another comment, or nothing.
    Note(String),
}

impl ListsInUse {
    /// The file is next to the rules, such as `/etc/doorman.blocklists`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("blocklists") }
    }

    /// For a purpose, these are its addresses.
    pub fn list(&self) -> io::Result<Vec<ListSource>> {
        let known = self.known()?.into_iter();
        Ok(known.filter(|(_, is_in_use)| *is_in_use).map(|(source, _)| source).collect())
    }

    /// Also those that are off. Each says whether it is in use.
    pub fn known(&self) -> io::Result<Vec<(ListSource, bool)>> {
        Ok(self.lines()?.into_iter().filter_map(Line::list).collect())
    }

    /// The same, given the text of the file.
    pub(crate) fn known_in(text: &str) -> Result<Vec<(ListSource, bool)>, String> {
        Ok(Line::all(text)?.into_iter().filter_map(Line::list).collect())
    }

    /// For a purpose, uses the lists that were in use for it before, or else the usual ones.
    pub fn add(&self, source: &ListSource) -> io::Result<()> {
        let mut lines = self.lines()?;
        let purpose = source.purpose().map(ListSource::Purpose);
        let is_on = purpose.as_ref().is_some_and(|purpose| lines.iter().any(|line| line.uses(purpose)));
        match (source, purpose) {
            (ListSource::Purpose(_), _) if is_on => return Ok(()),
            (ListSource::Address(_), Some(purpose)) if !is_on => {
                lines.retain(|line| !line.is_about(&purpose)); // someone begins another choice
            }
            _ => {}
        }
        let mut known = lines.iter_mut().filter(|line| line.is_about(source)).peekable();
        if known.peek().is_some() {
            known.for_each(|line| line.switch(true));
        } else {
            drop(known);
            lines.extend(source.usual().into_iter().map(|source| Line::List { source, is_in_use: true }));
        }
        self.save(&lines)
    }

    /// No longer uses it. An address stays as a comment, so that nobody has to find it again, unless it is one that
    /// comes with Doorman. A purpose remembers its lists. Says whether the list was in use.
    pub fn remove(&self, source: &ListSource) -> io::Result<bool> {
        let mut lines = self.lines()?;
        let is_in_use = lines.iter().any(|line| line.uses(source));
        let stays = match source {
            ListSource::Purpose(_) => true,
            ListSource::Address(_) => source.purpose().is_none(),
            ListSource::Own(_) => false,
        };
        if stays {
            lines.iter_mut().filter(|line| line.is_about(source)).for_each(|line| line.switch(false));
        } else {
            lines.retain(|line| !line.is_about(source));
        }
        self.save(&lines)?;
        Ok(is_in_use)
    }

    /// Says whether it was there, in use or not.
    pub fn forget(&self, source: &ListSource) -> io::Result<bool> {
        let mut lines = self.lines()?;
        let before = lines.len();
        lines.retain(|line| !line.is_about(source));
        self.save(&lines)?;
        Ok(lines.len() < before)
    }

    fn rename(&self, old: &str, new: &ListName) -> io::Result<()> {
        let rename =
            |line: &str| if line.trim().eq_ignore_ascii_case(old) { new.to_string() } else { line.to_string() };
        let text = read_if_there(&self.file)?;
        let renamed: String = text.lines().map(|line| rename(line) + "\n").collect();
        if renamed == text { Ok(()) } else { replace(&self.file, &renamed) }
    }

    fn lines(&self) -> io::Result<Vec<Line>> {
        let named = |mistake| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {mistake}", self.file.display()));
        Line::all(&read_if_there(&self.file)?).map_err(named)
    }

    fn save(&self, lines: &[Line]) -> io::Result<()> {
        let new: String = lines.iter().map(|line| format!("{line}\n")).collect();
        if new == read_if_there(&self.file)? { Ok(()) } else { replace(&self.file, &new) }
    }
}

impl Line {
    fn all(text: &str) -> Result<Vec<Self>, String> {
        let parse = |line: &str| {
            let address = |text: &str| text.trim().parse().map(ListSource::Address);
            let source = match line.trim().strip_prefix('#') {
                Some(comment) => address(comment),
                None => address(line).or_else(|_| line.trim().parse().map(ListSource::Own)),
            };
            let is_in_use = !line.trim().starts_with('#');
            match source {
                Ok(source) => Ok(Self::List { source, is_in_use }),
                Err(_) if !is_in_use || line.trim().is_empty() => Ok(Self::Note(line.to_string())),
                Err(_) => Err(format!("“{}” is neither the address nor the name of a list", line.trim())),
            }
        };
        text.lines().map(parse).collect()
    }

    /// With whether it is in use.
    fn list(self) -> Option<(ListSource, bool)> {
        if let Self::List { source, is_in_use } = self { Some((source, is_in_use)) } else { None }
    }

    /// A purpose stands for each of its lists.
    fn is_about(&self, wanted: &ListSource) -> bool {
        let Self::List { source, .. } = self else { return false };
        match wanted {
            ListSource::Purpose(purpose) => source.purpose() == Some(*purpose),
            _ => source == wanted,
        }
    }

    fn uses(&self, wanted: &ListSource) -> bool {
        matches!(self, Self::List { is_in_use: true, .. }) && self.is_about(wanted)
    }

    fn switch(&mut self, is_on: bool) {
        if let Self::List { is_in_use, .. } = self {
            *is_in_use = is_on;
        }
    }
}

impl fmt::Display for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::List { source, is_in_use: true } => source.fmt(formatter),
            Self::List { source, is_in_use: false } => write!(formatter, "# {source}"),
            Self::Note(text) => formatter.write_str(text),
        }
    }
}

/// The imported lists. A folder has a file for each.
pub struct OwnLists {
    folder: PathBuf,
}

impl OwnLists {
    /// The folder is next to the rules, such as `/etc/doorman.lists`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { folder: rules.as_ref().with_extension("lists") }
    }

    /// Sorted.
    pub fn names(&self) -> io::Result<Vec<ListName>> {
        let mut names: Vec<ListName> = self.file_names()?.iter().filter_map(|name| name.parse().ok()).collect();
        names.sort();
        Ok(names)
    }

    /// Since version 0.4, the name of a purpose stands for Doorman's own list. An older one with such a name gets
    /// another.
    pub(crate) fn rename_older(&self, in_use: &ListsInUse) -> io::Result<()> {
        for old in self.file_names()?.iter().filter(|name| name.parse::<Purpose>().is_ok()) {
            let new = format!("{old} (imported)").parse().expect("a short name");
            in_use.rename(old, &new)?;
            fs::rename(self.folder.join(format!("{old}.txt")), self.file(&new))?;
        }
        Ok(())
    }

    /// Without their endings.
    fn file_names(&self) -> io::Result<Vec<String>> {
        let files = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            files => files?.collect::<io::Result<Vec<_>>>()?,
        };
        let name = |file: &fs::DirEntry| Some(file.file_name().to_str()?.strip_suffix(".txt")?.to_string());
        Ok(files.iter().filter_map(name).collect())
    }

    pub fn read(&self, name: &ListName) -> io::Result<OwnList> {
        let text = fs::read_to_string(self.file(name)).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => io::Error::new(error.kind(), format!("there is no list {name}")),
            io::ErrorKind::InvalidData => io::Error::new(error.kind(), "its file is damaged"),
            _ => error,
        })?;
        Ok(OwnList::from(text.as_str()))
    }

    /// Replaces the list with this name, if there is one.
    pub fn save(&self, name: &ListName, mut list: OwnList) -> io::Result<()> {
        list.name = Some(name.clone());
        fs::create_dir_all(&self.folder)?;
        replace(&self.file(name), &list.to_string())
    }

    /// The text of each list.
    pub(crate) fn texts(&self) -> io::Result<BTreeMap<ListName, String>> {
        self.names()?.into_iter().map(|name| Ok((name.clone(), read_text(&self.file(&name))?))).collect()
    }

    /// Has these lists from now on, and no others.
    pub(crate) fn replace(&self, texts: &BTreeMap<ListName, String>) -> io::Result<()> {
        let old = self.names()?;
        for (name, text) in texts {
            fs::create_dir_all(&self.folder)?;
            replace(&self.file(name), text)?;
        }
        old.iter().filter(|name| !texts.contains_key(name)).try_for_each(|name| self.delete(name).map(drop))
    }

    /// Whatever is in it. Says whether it was there.
    pub fn delete(&self, name: &ListName) -> io::Result<bool> {
        match fs::remove_file(self.file(name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            result => result.map(|()| true),
        }
    }

    pub fn file(&self, name: &ListName) -> PathBuf {
        self.folder.join(format!("{name}.txt"))
    }
}
