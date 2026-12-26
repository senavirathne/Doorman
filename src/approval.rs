//! How a program has the firewall change something, which someone has to approve.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::{error, fmt, fs};

use form_urlencoded::Serializer;

use crate::{Command, Options, OwnList, RULES, Step, read_list};

/// Why nothing has changed.
#[derive(Debug)]
pub enum NotChanged {
    /// Someone has said no.
    Cancelled,
    /// There is no firewall to ask, or it doesn't listen to this user.
    Unheard(io::Error),
    Problem(String),
}

/// Has a running firewall change something, given the words of a command. The firewall asks the person at the Mac first, so
/// this can take a while. Returns what there is to say about the change.
pub fn change(socket: impl AsRef<Path>, words: &[String]) -> Result<String, NotChanged> {
    let request = Request::new(words).map_err(NotChanged::Problem)?;
    let mut firewall = BufReader::new(UnixStream::connect(socket).map_err(NotChanged::Unheard)?);
    let mut send = || -> io::Result<String> {
        firewall.get_mut().write_all(format!("change {}\n", request.encode()).as_bytes())?;
        // Doorman's own app proves with this that it is still the program that has sent the request.
        let mut code = String::new();
        firewall.read_line(&mut code)?;
        firewall.get_mut().write_all(code.trim_start_matches("repeat ").as_bytes())?;
        let mut answer = String::new();
        firewall.read_to_string(&mut answer)?;
        Ok(answer)
    };
    let answer = send().map_err(|_| NotChanged::Problem("Doorman has stopped.".to_string()))?;
    match answer.split_once('\n').unwrap_or((&answer, "")) {
        ("done", text) => Ok(text.to_string()),
        ("cancelled", _) => Err(NotChanged::Cancelled),
        ("problem", problem) => Err(NotChanged::Problem(problem.trim_end().to_string())),
        _ => Err(NotChanged::Problem("Doorman has stopped.".to_string())),
    }
}

/// The words of a command, with the texts of the files that it names. So the firewall opens no file that a user could
/// change after the approval.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Request {
    words: Vec<String>,
    files: Vec<(PathBuf, String)>,
}

impl Request {
    fn new(words: &[String]) -> Result<Self, String> {
        let request = Self { words: words.to_vec(), files: Vec::new() };
        let read = |file: &Path| match fs::read_to_string(file) {
            Ok(text) => Ok((file.to_path_buf(), text)),
            Err(error) => Err(format!("{}: {error}", file.display())),
        };
        let files = request.step()?.files().into_iter().map(read).collect::<Result<_, _>>()?;
        Ok(Self { files, ..request })
    }

    /// On one line.
    fn encode(&self) -> String {
        let mut pairs = Serializer::new(String::new());
        pairs.extend_pairs(self.words.iter().map(|word| ("word", word)));
        for (file, text) in &self.files {
            pairs.append_pair("file", &file.to_string_lossy()).append_pair("text", text);
        }
        pairs.finish()
    }

    pub(crate) fn decode(text: &str) -> Self {
        let mut request = Self::default();
        for (key, value) in form_urlencoded::parse(text.as_bytes()).into_owned() {
            match (key.as_str(), request.files.last_mut()) {
                ("word", _) => request.words.push(value),
                ("file", _) => request.files.push((value.into(), String::new())),
                ("text", Some((_, text))) => *text = value,
                _ => {}
            }
        }
        request
    }

    pub(crate) fn step(&self) -> Result<Step, String> {
        let Options { rules, step, .. } = Options::parse(&self.words).map_err(|error| error.to_string())?;
        if rules != Path::new(RULES) {
            return Err("Only root may change other rules than those in force.".to_string());
        }
        if step.command.is_change() { Ok(step.real()) } else { Err("This changes nothing.".to_string()) }
    }

    pub(crate) fn list(&self, file: &Path) -> io::Result<OwnList> {
        let text = self.files.iter().find(|(name, _)| name == file).map_or("", |(_, text)| text);
        read_list(text, file)
    }
}

impl Step {
    /// The files that it names.
    fn files(&self) -> Vec<&Path> {
        match &self.command {
            Command::ImportBlocklist(_, file) => vec![file],
            Command::Do(steps) => steps.iter().flat_map(Step::files).collect(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for NotChanged {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("cancelled, so nothing has changed"),
            Self::Unheard(error) => write!(formatter, "the firewall doesn't answer: {error}"),
            Self::Problem(problem) => formatter.write_str(problem),
        }
    }
}

impl error::Error for NotChanged {}
