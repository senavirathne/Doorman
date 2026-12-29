//! Who has signed the programs. Another program can take an app's place, but not its developer's signature.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::str::FromStr;

use sha2::{Digest, Sha256};

use crate::words::{OS, error_of_system};
use crate::{AppPath, Invalid};

const FILE: &str = "signers";

/// How the text of an unverified signer begins. A team never looks like what comes after it.
const UNVERIFIED: &str = "unverified";

/// Who has signed a program, as far as macOS can confirm it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Signer {
    /// The program is a part of macOS.
    Apple,
    /// The team is what Apple calls a developer. Its name can change.
    Developer {
        name: String,
        team: String,
    },
    Unverified(Unverified),
}

/// Why nobody can say who has made a program. These are different reasons to act, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unverified {
    /// The signature says that the program is complete, but not who has made it.
    AdHoc,
    /// Apple doesn't confirm the certificate.
    Certificate,
    /// There is no signature.
    Unsigned,
    /// The program isn't what someone has signed.
    Invalid { check: Check, code: i32 },
    /// macOS couldn't finish a check. That says nothing about the program.
    Unavailable { check: Check, code: i32 },
    /// The program had quit before macOS could check it.
    Quit,
    /// Versions before 0.7.3 had one word for all of these.
    Legacy,
}

/// The step of a check that has given an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Check {
    /// To find the process.
    Process,
    /// To compare the running program with its signature.
    Program,
    /// To find the program's file.
    File,
    /// To find out whose certificate it is.
    Certificate,
}

impl Signer {
    /// Whether macOS has given an answer. A check that it couldn't finish is none.
    pub fn is_conclusive(&self) -> bool {
        use Unverified::{Legacy, Quit, Unavailable};
        !matches!(self, Self::Unverified(Unavailable { .. } | Quit | Legacy))
    }

    /// Then there is nobody to decide about.
    pub(crate) fn has_quit(&self) -> bool {
        *self == Self::Unverified(Unverified::Quit)
    }

    pub fn is_verified(&self) -> bool {
        !matches!(self, Self::Unverified(_))
    }

    /// For people.
    pub fn label(&self) -> String {
        match self {
            Self::Unverified(reason) => reason.label(),
            _ => self.to_string(),
        }
    }

    /// Takes the name from the title of the developer's certificate, such as `Developer ID Application: Dropbox,
    /// Inc. (G7HH3F8CAK)`. Apps from the App Store have a certificate of Apple's.
    pub fn developer(certificate: &str, team: &str) -> Self {
        let name = certificate.split_once(": ").map_or("App Store", |(_, name)| name);
        let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
        Self::Developer { name: plain(name), team: team.replace(|letter: char| !letter.is_ascii_alphanumeric(), "") }
    }

    /// From a certificate on Windows, which has no number for a developer. So one is made from what stays the same in the next
    /// certificate: the name of the company, and its town, state and country.
    pub fn publisher(name: &str, place: [&str; 3]) -> Self {
        let digest = Sha256::digest([&[name][..], &place].concat().join("\n"));
        let team = digest[..5].iter().map(|byte| format!("{byte:02X}")).collect();
        Self::Developer { name: plain(name), team }
    }

    /// The certificate of a developer can be a new one, and the error of an invalid signature another one.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Developer { team, .. }, Self::Developer { team: other, .. }) => team == other,
            (Self::Unverified(Unverified::Invalid { .. }), Self::Unverified(Unverified::Invalid { .. })) => true,
            _ => self == other,
        }
    }
}

/// On one line, and without anything that nobody sees.
fn plain(name: &str) -> String {
    let is_plain = |letter: &char| !letter.is_control();
    let words = name.split_whitespace().map(|word| word.chars().filter(is_plain).collect::<String>());
    words.collect::<Vec<_>>().join(" ")
}

impl Unverified {
    /// What an error of Windows says about the program.
    pub fn because_of_windows(check: Check, code: i32) -> Self {
        // From <winerror.h>
        const UNSIGNED: [u32; 3] = [
            0x800b_0100, // no signature
            0x800b_0001, // nobody knows how such a file would be signed
            0x800b_0003,
        ];
        const INVALID: [u32; 4] = [
            0x8009_6010, // the program has been changed
            0x800b_010c, // the certificate has been taken back
            0x800b_0111, // Windows, or the owner of the PC, doesn't trust it
            0x800b_0004,
        ];
        const UNTRUSTED: [u32; 6] = [
            0x800b_0109, // nobody confirms the certificate
            0x800b_010a,
            0x800b_0112,
            0x800b_0101, // it has expired, and nobody says when the program was signed
            0x800b_0110, // it isn't for programs
            0x8009_2026, // it is too weak
        ];
        match code.cast_unsigned() {
            code if UNSIGNED.contains(&code) => Self::Unsigned,
            code if UNTRUSTED.contains(&code) => Self::Certificate,
            invalid if INVALID.contains(&invalid) => Self::Invalid { check, code },
            _ => Self::Unavailable { check, code },
        }
    }

    /// What an error of Apple's framework says about the program. Most say something about the check only.
    pub fn because(check: Check, code: i32) -> Self {
        // From <Security/CSCommon.h>, and the last one from <Security/cssmapple.h>
        const NO_SUCH_CODE: i32 = -67065;
        const UNSIGNED: i32 = -67062;
        const SIGNATURE_UNTRUSTED: i32 = -66996;
        const INVALID: [i32; 12] = [
            -67063, // the running program has been changed
            -67061, // the program or the signature has been changed
            -67057,
            -67056,
            -67055,
            -67054,         // a resource has been added, removed or changed
            -67045,         // the signature has a wrong format
            -67030,         // Info.plist has been changed
            -67023,         // the list of resources has been changed
            -67010,         // the main program has a wrong format
            -66992,         // Apple has taken its notarization back
            -2_147_409_652, // Apple has taken the certificate back
        ];
        match code {
            NO_SUCH_CODE => Self::Quit,
            UNSIGNED => Self::Unsigned,
            SIGNATURE_UNTRUSTED => Self::Certificate,
            code if INVALID.contains(&code) => Self::Invalid { check, code },
            code => Self::Unavailable { check, code },
        }
    }

    /// First what it is, and then what that means.
    pub fn label(self) -> String {
        let meaning = match self {
            Self::AdHoc | Self::Certificate => "publisher unverified".to_string(),
            Self::Unsigned => "publisher unknown".to_string(),
            Self::Invalid { code, .. } | Self::Unavailable { code, .. } => error_of_system(code),
            Self::Quit => "the program had quit".to_string(),
            Self::Legacy => "reason unavailable".to_string(),
        };
        format!("{} · {meaning}", self.name())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::AdHoc => "Ad hoc signature",
            Self::Certificate if cfg!(windows) => "Certificate not trusted",
            Self::Certificate => "Certificate not from Apple",
            Self::Unsigned => "No signature",
            Self::Invalid { .. } => "Invalid signature",
            Self::Unavailable { .. } | Self::Quit => "Signature not checked",
            Self::Legacy => "Legacy result",
        }
    }
}

impl Check {
    const ALL: [(Self, &str); 4] = [
        (Self::Process, "process"),
        (Self::Program, "program"),
        (Self::File, "file"),
        (Self::Certificate, "certificate"),
    ];
}

impl From<Unverified> for Signer {
    fn from(reason: Unverified) -> Self {
        Self::Unverified(reason)
    }
}

/// What an alert asks when an app that has rules has another signature than before, or when macOS can't check it.
pub struct SignerQuestion {
    pub title: String,
    pub text: String,
}

impl SignerQuestion {
    pub fn new(app: &AppPath, before: &Signer, now: &Signer) -> Self {
        let (name, label) = (app.name(), now.label());
        if !now.is_conclusive() {
            return Self {
                title: format!("Doorman: {OS} can’t check who signed “{name}”"),
                text: format!(
                    "{app}\nIt was signed by {before} before. Now: {label}.\n\nThat can happen after an update. If so, \
                     quit the app and open it again. If you allow it, it can use its rules until Doorman starts again."
                ),
            };
        }
        let change = if now.is_verified() {
            format!("It was signed by {before}, and now by {label}.")
        } else {
            format!("It was signed by {before}. Now: {label}.")
        };
        Self {
            title: format!("Doorman: “{name}” has another signature now"),
            text: format!(
                "{app}\n{change}\n\nAnother program may have taken its place. If you allow it, it can use the rules for \
                 the old one."
            ),
        }
    }
}

/// The signers of the apps that have rules of their own. A file in the folder has one on each line.
pub(crate) struct KnownSigners {
    folder: PathBuf,
    known: BTreeMap<AppPath, Vec<Signer>>,
    /// What someone didn't accept. That is forgotten at the next start.
    refused: HashSet<(AppPath, Signer)>,
    /// The apps that someone has let go on although macOS couldn't check them. That is forgotten too.
    excused: HashSet<AppPath>,
}

pub(crate) enum Verdict {
    Genuine,
    Refused,
    /// The app had this signer before. Somebody else has signed it now, or macOS can't say who.
    Different(Signer),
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
        Self { folder, known, refused: HashSet::new(), excused: HashSet::new() }
    }

    /// The first signer of an app is fine, and so is any after an unverified one.
    pub(crate) fn judge(&self, app: &AppPath, signer: &Signer) -> Verdict {
        let known = self.known.get(app).map(Vec::as_slice).unwrap_or_default();
        let Some(before) = known.iter().find(|known| known.is_verified()) else { return Verdict::Genuine };
        let is_known = if signer.is_conclusive() {
            known.iter().any(|known| known.is_same(signer))
        } else {
            self.excused.contains(app)
        };
        if is_known {
            Verdict::Genuine
        } else if self.refused.contains(&(app.clone(), signer.clone())) {
            Verdict::Refused
        } else {
            Verdict::Different(before.clone())
        }
    }

    /// Someone has let the app go on, although macOS can't check it.
    pub(crate) fn excuse(&mut self, app: &AppPath) {
        self.excused.insert(app.clone());
    }

    /// Someone has accepted it, or it is the first one. A check that macOS couldn't finish says nothing for the next time.
    pub(crate) fn accept(&mut self, app: &AppPath, signer: &Signer) -> io::Result<()> {
        if !signer.is_conclusive() {
            return Ok(());
        }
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
            "nobody" => Ok(Unverified::Legacy.into()),
            _ => match text.strip_suffix(')').and_then(|text| text.rsplit_once(" (")).ok_or(Invalid)? {
                (UNVERIFIED, reason) => reason.parse().map(Self::Unverified),
                ("", _) | (_, "") => Err(Invalid),
                (name, team) => Ok(Self::Developer { name: name.into(), team: team.into() }),
            },
        }
    }
}

impl fmt::Display for Signer {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Apple => formatter.write_str("Apple"),
            Self::Unverified(Unverified::Legacy) => formatter.write_str("nobody"),
            Self::Unverified(reason) => write!(formatter, "{UNVERIFIED} ({reason})"),
            Self::Developer { name, team } => write!(formatter, "{name} ({team})"),
        }
    }
}

impl FromStr for Unverified {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        match text {
            "ad hoc" => Ok(Self::AdHoc),
            "certificate" => Ok(Self::Certificate),
            "unsigned" => Ok(Self::Unsigned),
            "quit" => Ok(Self::Quit),
            _ => {
                let [result, check, code] = text.split(' ').collect::<Vec<_>>()[..] else { return Err(Invalid) };
                let check = Check::ALL.iter().find(|(_, name)| *name == check).ok_or(Invalid)?.0;
                let code = code.parse().map_err(|_| Invalid)?;
                match result {
                    "invalid" => Ok(Self::Invalid { check, code }),
                    "unavailable" => Ok(Self::Unavailable { check, code }),
                    _ => Err(Invalid),
                }
            }
        }
    }
}

impl fmt::Display for Unverified {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::AdHoc => formatter.write_str("ad hoc"),
            Self::Certificate => formatter.write_str("certificate"),
            Self::Unsigned => formatter.write_str("unsigned"),
            Self::Invalid { check, code } => write!(formatter, "invalid {check} {code}"),
            Self::Unavailable { check, code } => write!(formatter, "unavailable {check} {code}"),
            Self::Quit => formatter.write_str("quit"),
            Self::Legacy => formatter.write_str("legacy"),
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(Self::ALL.iter().find(|(check, _)| check == self).map_or("", |(_, name)| name))
    }
}
