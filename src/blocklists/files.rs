//! The files that say which lists to use, and those with the lists that someone has imported.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{ListSource, OwnList, SUGGESTIONS};
use crate::ListName;

/// The lists to use, in a file with an address or a name on each line. The address of a list that is off is a comment.
pub struct ListsInUse {
    file: PathBuf,
}

impl ListsInUse {
    /// The file is next to the rules, such as `/etc/doorman.blocklists`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("blocklists") }
    }

    pub fn list(&self) -> io::Result<Vec<ListSource>> {
        let known = self.known()?.into_iter();
        Ok(known.filter(|(_, is_in_use)| *is_in_use).map(|(source, _)| source).collect())
    }

    /// Also those that are off. Each says whether it is in use.
    pub fn known(&self) -> io::Result<Vec<(ListSource, bool)>> {
        let parse = |line: &str| match line.strip_prefix('#') {
            Some(comment) => Ok(comment.trim().parse().ok().map(|address| (ListSource::Address(address), false))),
            None if line.is_empty() => Ok(None),
            None => {
                let mistake =
                    || format!("{}: “{line}” is neither the address nor the name of a list", self.file.display());
                let source = line.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, mistake()))?;
                Ok(Some((source, true)))
            }
        };
        self.read()?.lines().map(str::trim).filter_map(|line| parse(line).transpose()).collect()
    }

    pub fn add(&self, source: &ListSource) -> io::Result<()> {
        let is_known = self.known()?.iter().any(|(other, _)| other == source);
        if is_known {
            self.change(source, Some(source.to_string()))
        } else {
            replace(&self.file, format!("{}{source}\n", self.read()?))
        }
    }

    /// No longer uses it. An address stays as a comment, so that nobody has to find it again, unless it is one that
    /// Doorman suggests. Says whether the list was in use.
    pub fn remove(&self, source: &ListSource) -> io::Result<bool> {
        let is_in_use = self.list()?.contains(source);
        let is_suggested = SUGGESTIONS.iter().any(|(_, address)| *address == source.to_string());
        let stays = matches!(source, ListSource::Address(_)) && !is_suggested;
        self.change(source, stays.then(|| format!("# {source}")))?;
        Ok(is_in_use)
    }

    /// Says whether it was there, in use or not.
    pub fn forget(&self, source: &ListSource) -> io::Result<bool> {
        let is_known = self.known()?.iter().any(|(other, _)| other == source);
        self.change(source, None)?;
        Ok(is_known)
    }

    /// Puts another line in place of the source's, or none.
    fn change(&self, source: &ListSource, new: Option<String>) -> io::Result<()> {
        let (text, source) = (self.read()?, source.to_string());
        let lines = text.lines().filter_map(|line| {
            let is_it =
                line.trim() == source || line.trim().strip_prefix('#').is_some_and(|line| line.trim() == source);
            if is_it { new.clone() } else { Some(line.to_string()) }
        });
        let new: String = lines.map(|line| line + "\n").collect();
        if new == text { Ok(()) } else { replace(&self.file, new) }
    }

    fn read(&self) -> io::Result<String> {
        match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            text => text,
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
        let files = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            files => files?.map(|file| Ok(file?.file_name())).collect::<io::Result<Vec<_>>>()?,
        };
        let name = |file: &std::ffi::OsString| file.to_str()?.strip_suffix(".txt")?.parse().ok();
        let mut names: Vec<ListName> = files.iter().filter_map(name).collect();
        names.sort();
        Ok(names)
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
        replace(&self.file(name), list.to_string())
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

/// Changes the file in one step: a reader sees the old text or the new one.
fn replace(file: &Path, text: String) -> io::Result<()> {
    let new = file.with_extension(format!("new-{}", std::process::id()));
    fs::write(&new, text)?;
    fs::rename(new, file)
}
