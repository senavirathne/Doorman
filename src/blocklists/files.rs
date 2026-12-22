//! The files that say which lists to use, and those with the lists that someone has imported.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{ListSource, OwnList};
use crate::ListName;

/// The lists to use, in a file with an address or a name on each line.
pub struct ListsInUse {
    file: PathBuf,
}

impl ListsInUse {
    /// The file is next to the rules, such as `/etc/doorman.blocklists`.
    pub fn new(rules: impl AsRef<Path>) -> Self {
        Self { file: rules.as_ref().with_extension("blocklists") }
    }

    pub fn list(&self) -> io::Result<Vec<ListSource>> {
        let parse = |line: &str| {
            let mistake =
                |_| format!("{}: “{line}” is neither the address nor the name of a list", self.file.display());
            line.parse().map_err(|error| io::Error::new(io::ErrorKind::InvalidData, mistake(error)))
        };
        let is_source = |line: &&str| !line.is_empty() && !line.starts_with('#');
        self.read()?.lines().map(str::trim).filter(is_source).map(parse).collect()
    }

    pub fn add(&self, source: &ListSource) -> io::Result<()> {
        if self.list()?.contains(source) { Ok(()) } else { replace(&self.file, format!("{}{source}\n", self.read()?)) }
    }

    /// Says whether it was there.
    pub fn remove(&self, source: &ListSource) -> io::Result<bool> {
        let is_in_use = self.list()?.contains(source);
        if is_in_use {
            let (text, source) = (self.read()?, source.to_string());
            let others = text.lines().filter(|line| line.trim() != source);
            replace(&self.file, others.map(|line| format!("{line}\n")).collect())?;
        }
        Ok(is_in_use)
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

    pub fn delete(&self, name: &ListName) -> io::Result<()> {
        self.read(name)?;
        fs::remove_file(self.file(name))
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
