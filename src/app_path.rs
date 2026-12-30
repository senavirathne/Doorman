//! Programs, app bundles and folders, by their full paths. How a path begins says whether it is from a Mac or from a PC with
//! Windows, so every system can test both.

use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::str::FromStr;

use crate::{Invalid, Pattern, system};

/// The full path of a program, an app bundle or a folder. On Windows, two paths are the same if they only differ in upper and
/// lower case, or in the version of the app, which often has a folder of its own.
#[derive(Clone, Debug)]
pub struct AppPath {
    text: String,
    /// What two paths of the same app have in common. None if that is the whole text, as on a Mac.
    identity: Option<String>,
}

impl AppPath {
    /// Whether a text begins like a full path.
    pub(crate) fn is_begun_by(text: &str) -> bool {
        text.starts_with('/') || windows::root(text).is_some()
    }

    fn of_windows(text: String) -> Self {
        let identity = Some(windows::without_version(&text).to_lowercase());
        Self { text, identity }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    fn identity(&self) -> &str {
        self.identity.as_ref().unwrap_or(&self.text)
    }

    /// How narrow a rule for it is.
    pub(crate) fn specificity(&self) -> usize {
        self.identity().len()
    }

    /// Follows links. The path of a Mac leads nowhere on Windows, and the other way round.
    pub(crate) fn real(self) -> Self {
        let target = fs::canonicalize(&self.text).ok().or_else(|| system::program_behind(Path::new(&self.text)));
        let target = target.and_then(|target| target.to_str()?.parse::<Self>().ok());
        target.filter(|target| target.is_of_windows() == self.is_of_windows()).unwrap_or(self)
    }

    /// Whether nothing is there. If Doorman may not look, it doesn't say so.
    pub(crate) fn is_missing(&self) -> bool {
        matches!(fs::exists(&self.text), Ok(false)) && !(self.is_of_windows() && windows::has_version(&self.text))
    }

    /// Whether it is a file, and no folder with several programs.
    pub(crate) fn is_program(&self) -> bool {
        fs::metadata(&self.text).is_ok_and(|it| it.is_file())
    }

    fn is_of_windows(&self) -> bool {
        self.identity.is_some()
    }

    /// What people take for the app: on a Mac, the outermost app bundle around a program, or the program itself. An app's
    /// helpers count as the app, and so do its versions if each has a file of its own, such as `claude/versions/2.1.355`. On
    /// Windows, it is the program without its version, or the package that is from the Store.
    pub fn bundle(&self) -> Self {
        if self.is_of_windows() {
            Self::of_windows(windows::bundle(&self.text))
        } else {
            Self { text: mac::bundle(&self.text).to_string(), identity: None }
        }
    }

    /// What people call the app.
    pub fn name(&self) -> &str {
        if self.is_of_windows() { windows::name(&self.text) } else { mac::name(&self.text) }
    }

    /// Whether it is one of the many background programs that nobody has installed or opened.
    pub(crate) fn is_part_of_system(&self) -> bool {
        if self.is_of_windows() {
            windows::is_part_of_system(self.identity())
        } else {
            mac::is_part_of_system(&self.text)
        }
    }

    pub fn contains(&self, other: &Self) -> bool {
        let rest = other.identity().strip_prefix(self.identity());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(separator(&self.text)))
    }

    /// Whether the pattern is for the program, or for a folder around it.
    pub(crate) fn matches(&self, pattern: &Pattern) -> bool {
        let matches = |pattern: &Pattern, path: &str| folders(path).any(|folder| pattern.matches(folder));
        if !self.is_of_windows() {
            return matches(pattern, &self.text);
        }
        let pattern = Pattern::new(pattern.as_str().to_lowercase()); // which can name the version
        matches(&pattern, self.identity()) || matches(&pattern, &self.text.to_lowercase())
    }
}

/// The last part of a path, also of one that somebody has typed for a script, such as `Tools/backup.py`. On a Mac, a name can
/// have a backslash in it.
pub(crate) fn file_name(path: &str) -> &str {
    let is_on_mac = path.starts_with('/');
    path.rsplit(|letter| letter == '/' || letter == '\\' && !is_on_mac).next().unwrap_or_default()
}

fn separator(path: &str) -> char {
    if path.starts_with('/') { '/' } else { '\\' }
}

/// A path, and then the folders around it.
fn folders(path: &str) -> impl Iterator<Item = &str> {
    let separator = separator(path);
    std::iter::successors(Some(path), move |path| Some(path.rsplit_once(separator)?.0))
}

impl PartialEq for AppPath {
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

impl Eq for AppPath {}

impl PartialOrd for AppPath {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AppPath {
    fn cmp(&self, other: &Self) -> Ordering {
        self.identity().cmp(other.identity())
    }
}

impl Hash for AppPath {
    fn hash<State: Hasher>(&self, state: &mut State) {
        self.identity().hash(state);
    }
}

impl FromStr for AppPath {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        if let Some(path) = windows::full_path(text) {
            return Ok(Self::of_windows(path));
        }
        let path = text.strip_suffix('/').unwrap_or(text);
        if path.starts_with('/') && !path.contains(char::is_control) {
            Ok(Self { text: path.to_string(), identity: None })
        } else {
            Err(Invalid)
        }
    }
}

impl fmt::Display for AppPath {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

mod mac {
    const VERSIONS: &str = "/versions";

    pub fn bundle(path: &str) -> &str {
        if let Some(start) = path.find(".app/") {
            return &path[..start + ".app".len()];
        }
        let is_version = |file: &str| file.contains('.') && file.chars().all(|c| c.is_ascii_digit() || c == '.');
        match path.rsplit_once('/') {
            Some((folder, file)) if folder.ends_with(VERSIONS) && is_version(file) => folder,
            _ => path,
        }
    }

    pub fn name(path: &str) -> &str {
        let bundle = bundle(path);
        let file = super::file_name(bundle.strip_suffix(VERSIONS).unwrap_or(bundle));
        file.strip_suffix(".app").unwrap_or(file)
    }

    pub fn is_part_of_system(path: &str) -> bool {
        let folders = ["/System", "/usr/libexec", "/usr/sbin", "/sbin"];
        let is_inside = |folder: &str| path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'));
        folders.into_iter().any(is_inside) && !path.contains("/Applications/")
    }
}

mod windows {
    use std::fs;
    use std::ops::Range;

    /// The folder with the packages from the Store, in lower case.
    const STORE: &str = r"\windowsapps\";
    /// Of a folder that has a file for each version of an app.
    const VERSIONS: &str = "versions";
    const EXE: &str = ".exe";

    /// Such as `C:\` or `\\`, which leads to another computer.
    pub fn root(text: &str) -> Option<&str> {
        match text.as_bytes() {
            [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic() => Some(&text[..3]),
            [b'\\', b'\\', ..] => Some(&text[..2]),
            _ => None,
        }
    }

    /// The way that Windows writes it. None if it isn't a full path.
    pub fn full_path(text: &str) -> Option<String> {
        let text = text.replace('/', r"\");
        // How Windows' own functions begin long paths.
        let text = match text.strip_prefix(r"\\?\") {
            Some(long) => long.strip_prefix(r"UNC\").map_or(long.to_string(), |share| format!(r"\\{share}")),
            None => text,
        };
        let root = root(&text)?;
        let parts: Vec<&str> = text[root.len()..].split('\\').filter(|part| !part.is_empty()).collect();
        let is_name = |part: &&str| !part.contains(|letter: char| letter.is_control() || r#"<>:"|?"#.contains(letter));
        let fewest = if root == r"\\" { 3 } else { 1 }; // a computer and its share aren't a program yet
        let is_path = parts.len() >= fewest && parts.iter().all(is_name);
        is_path.then(|| root.to_uppercase() + &parts.join(r"\"))
    }

    /// Leaves out what changes with an update: folders that have a version as their name, and the one in the name of a package.
    pub fn without_version(path: &str) -> String {
        let mut path = path.to_string();
        if let Some(package) = package(&path)
            && let [name, _, _, _, publisher] = path[package.clone()].split('_').collect::<Vec<_>>()[..]
        {
            let family = format!("{name}_{publisher}");
            path.replace_range(package, &family);
        }
        let (folders, file) = path.rsplit_once('\\').unwrap_or_default();
        let mut parts: Vec<&str> = folders.split('\\').filter(|folder| !is_version(folder)).collect();
        if !is_file_of_version(&path) {
            parts.push(file);
        }
        parts.join(r"\")
    }

    /// An app from the Store is its whole package.
    pub fn bundle(path: &str) -> String {
        let mut path = without_version(path);
        if let Some(package) = package(&path) {
            path.truncate(package.end);
        }
        path
    }

    pub fn name(path: &str) -> &str {
        if let Some(package) = package(path) {
            let name = path[package].split('_').next().unwrap_or_default();
            return name.split_once('.').map_or(name, |(_publisher, name)| name);
        }
        let folder = |path| str::rsplit_once(path, '\\').map_or(path, |(folder, _)| folder);
        let app = if is_file_of_version(path) { folder(path) } else { path };
        let app = if super::file_name(app).eq_ignore_ascii_case(VERSIONS) { folder(app) } else { app };
        without_exe(super::file_name(app))
    }

    /// The path is in lower case, and without a version.
    pub fn is_part_of_system(path: &str) -> bool {
        // People start these themselves.
        const TOOLS: [&str; 6] = ["curl.exe", "ftp.exe", "mstsc.exe", "ping.exe", "powershell.exe", "ssh.exe"];
        let folders = [r"windows\", r"programdata\microsoft\windows defender\", r"program files\windows defender\"];
        let on_drive = root(path).and_then(|root| path.strip_prefix(root)).unwrap_or_default();
        folders.iter().any(|folder| on_drive.starts_with(folder)) && !TOOLS.contains(&super::file_name(path))
    }

    /// Whether the app is there in a folder with its version.
    pub fn has_version(path: &str) -> bool {
        path.match_indices('\\').any(|(at, _)| {
            let (folder, rest) = (&path[..=at], &path[at + 1..]);
            let versions = fs::read_dir(folder).into_iter().flatten().flatten();
            let mut versions = versions.filter(|entry| entry.file_name().to_str().is_some_and(is_version));
            versions.any(|version| version.path().join(rest).exists())
        })
    }

    /// Such as `app-1.0.9175`, `131.0.2903.112`, `v20.10.0` or `4.18.24090.11-0`. With a single dot, it can also be a name.
    fn is_version(folder: &str) -> bool {
        folder.strip_prefix("app-").is_some_and(|number| is_number(number, 1))
            || is_number(folder.strip_prefix('v').unwrap_or(folder), 2)
    }

    /// Such as `claude\versions\2.1.355.exe`.
    fn is_file_of_version(path: &str) -> bool {
        path.rsplit_once('\\').is_some_and(|(folder, file)| {
            super::file_name(folder).eq_ignore_ascii_case(VERSIONS) && is_number(without_exe(file), 1)
        })
    }

    fn is_number(text: &str, fewest_dots: usize) -> bool {
        text.starts_with(|letter: char| letter.is_ascii_digit())
            && text.chars().all(|letter| letter.is_ascii_digit() || matches!(letter, '.' | '-'))
            && text.matches('.').count() >= fewest_dots
    }

    /// Where the path has the name of a package from the Store. That is `Name_Version_Processor_Language_Publisher`, or
    /// `Name_Publisher` for all of its versions.
    fn package(path: &str) -> Option<Range<usize>> {
        let start = path.to_ascii_lowercase().find(STORE)? + STORE.len();
        let end = path[start..].find('\\').map_or(path.len(), |length| start + length);
        path[start..end].contains('_').then_some(start..end)
    }

    fn without_exe(file: &str) -> &str {
        let end = file.len().saturating_sub(EXE.len());
        if file.get(end..).is_some_and(|end| end.eq_ignore_ascii_case(EXE)) { &file[..end] } else { file }
    }
}
