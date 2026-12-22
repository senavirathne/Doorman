use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Rules;

/// The rules on disk. They are read for each connection, so an edit applies at once.
pub struct RulesFile {
    path: PathBuf,
}

impl RulesFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A missing file has no rules.
    pub fn load(&self) -> io::Result<Rules> {
        let text = match fs::read_to_string(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            text => text.map_err(|error| self.named(error.kind(), error))?,
        };
        text.parse().map_err(|mistake| self.named(io::ErrorKind::InvalidData, mistake))
    }

    /// Changes the rules in one step: a reader sees the old file or the new one, never half of it.
    pub fn change<T>(&self, change: impl FnOnce(&mut Rules) -> T) -> io::Result<T> {
        let mut rules = self.load()?;
        let result = change(&mut rules);
        let path = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone()); // a link stays a link
        let new = path.with_extension(format!("new-{}", std::process::id()));
        fs::write(&new, rules.to_string())
            .and_then(|()| fs::rename(&new, &path))
            .map_err(|error| self.named(error.kind(), error))?;
        Ok(result)
    }

    fn named(&self, kind: io::ErrorKind, error: impl std::fmt::Display) -> io::Error {
        io::Error::new(kind, format!("{}: {error}", self.path.display()))
    }
}
