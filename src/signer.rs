//! Who signed the programs. Another program can take an app's place, but not its developer's signature.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::str::FromStr;

use crate::{AppPath, Invalid};

const FILE: &str = "signers";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Signer {
    /// The program is a part of macOS.
    Apple,
    /// The team is what Apple calls a developer. Its name can change.
    Developer { name: String, team: String },
    /// The program has no signature, a broken one, or one without a certificate.
    Nobody,
}

impl Signer {
    /// Takes the name from the title of the developer's certificate, such as `Developer ID Application: Dropbox,
    /// Inc. (G7HH3F8CAK)`. Apps from the App Store have a certificate of Apple's.
    pub fn developer(certificate: &str, team: &str) -> Self {
        let name = certificate.split_once(": ").map_or("App Store", |(_, name)| name);
        let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
        let is_plain = |letter: &char| !letter.is_control();
        let words = name.split_whitespace().map(|word| word.chars().filter(is_plain).collect::<String>());
        Self::Developer {
            name: words.collect::<Vec<_>>().join(" "),
            team: team.replace(|letter: char| !letter.is_ascii_alphanumeric(), ""),
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Developer { team, .. }, Self::Developer { team: other, .. }) => team == other,
            _ => self == other,
        }
    }
}

/// The signers of the apps that have rules of their own. A file in the folder has one on each line.
pub(crate) struct KnownSigners {
    folder: PathBuf,
    known: BTreeMap<AppPath, Vec<Signer>>,
    /// What someone didn't accept. That is forgotten at the next start.
    refused: HashSet<(AppPath, Signer)>,
}

pub(crate) enum Verdict {
    Genuine,
    Refused,
    /// The app had this signer before.
    Changed(Signer),
}

impl KnownSigners {
    /// Does without the lines that it can't read.
    pub(crate) fn new(folder: PathBuf) -> Self {
        let file = folder.join(FILE);
        let mut known = BTreeMap::<_, Vec<_>>::new();
        for (app, signer) in
            fs::read_to_string(&file).unwrap_or_default().lines().filter_map(|line| line.split_once('\t'))
        {
            if let (Ok(app), Ok(signer)) = (app.parse(), signer.parse()) {
                known.entry(app).or_default().push(signer);
            }
        }
        Self { folder, known, refused: HashSet::new() }
    }

    /// The first signer of an app is fine, and so is any after nobody.
    pub(crate) fn judge(&self, app: &AppPath, signer: &Signer) -> Verdict {
        let known = self.known.get(app).map(Vec::as_slice).unwrap_or_default();
        let before = known.iter().find(|known| **known != Signer::Nobody);
        match before {
            Some(before) if !known.iter().any(|known| known.is_same(signer)) => {
                let is_refused = self.refused.contains(&(app.clone(), signer.clone()));
                if is_refused { Verdict::Refused } else { Verdict::Changed(before.clone()) }
            }
            _ => Verdict::Genuine,
        }
    }

    pub(crate) fn accept(&mut self, app: &AppPath, signer: &Signer) -> io::Result<()> {
        let known = self.known.entry(app.clone()).or_default();
        if known.iter().any(|known| known.is_same(signer)) {
            return Ok(());
        }
        known.push(signer.clone());
        let lines =
            self.known.iter().flat_map(|(app, signers)| signers.iter().map(move |signer| format!("{app}\t{signer}\n")));
        let file = self.folder.join(FILE);
        let new = file.with_extension("new");
        fs::create_dir_all(&self.folder)?;
        fs::write(&new, lines.collect::<String>())?;
        fs::rename(new, file)
    }

    pub(crate) fn refuse(&mut self, app: &AppPath, signer: &Signer) {
        self.refused.insert((app.clone(), signer.clone()));
    }
}

impl FromStr for Signer {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "Apple" => Ok(Self::Apple),
            "nobody" => Ok(Self::Nobody),
            _ => {
                let (name, team) = text.strip_suffix(')').and_then(|text| text.rsplit_once(" (")).ok_or(Invalid)?;
                let is_empty = name.is_empty() || team.is_empty();
                if is_empty { Err(Invalid) } else { Ok(Self::Developer { name: name.into(), team: team.into() }) }
            }
        }
    }
}

impl fmt::Display for Signer {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Apple => formatter.write_str("Apple"),
            Self::Nobody => formatter.write_str("nobody"),
            Self::Developer { name, team } => write!(formatter, "{name} ({team})"),
        }
    }
}
