//! How a program has the firewall change something, which someone has to approve.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::{error, fmt};

use form_urlencoded::Serializer;

use crate::system::make_way_for_dialog;
use crate::{Command, LocalStream, Options, Settings, Step, read_text, rules_path, user_folder};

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
    let mut firewall = BufReader::new(LocalStream::connect(socket).map_err(NotChanged::Unheard)?);
    make_way_for_dialog();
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
    /// Those of the user, if the command is about them too.
    pub settings: Option<Settings>,
}

impl Request {
    fn new(words: &[String]) -> Result<Self, String> {
        let request = Self { words: words.to_vec(), ..Self::default() };
        let step = request.step()?;
        let read = |file: &Path| Ok((file.to_path_buf(), read_text(file).map_err(|error| error.to_string())?));
        let files = step.files().into_iter().map(read).collect::<Result<_, String>>()?;
        let is_about_settings = matches!(step.command, Command::Import(_) | Command::Reset(_));
        let settings = is_about_settings.then(|| Settings::load(&user_folder()));
        Ok(Self { files, settings, ..request })
    }

    /// On one line.
    fn encode(&self) -> String {
        let mut pairs = Serializer::new(String::new());
        pairs.extend_pairs(self.words.iter().map(|word| ("word", word)));
        for (file, text) in &self.files {
            pairs.append_pair("file", &file.to_string_lossy()).append_pair("text", text);
        }
        if let Some(settings) = &self.settings {
            pairs.append_pair("settings", &settings.to_string());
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
                ("settings", _) => request.settings = Some(value.as_str().into()),
                _ => {}
            }
        }
        request
    }

    pub(crate) fn step(&self) -> Result<Step, String> {
        let Options { rules, step, .. } = Options::parse(&self.words).map_err(|error| error.to_string())?;
        if rules != rules_path() {
            return Err("Only root may change other rules than those in force.".to_string());
        }
        if step.command.is_change() { Ok(step.real()) } else { Err("This changes nothing.".to_string()) }
    }

    /// The text of a file that it names.
    pub(crate) fn file(&self, file: &Path) -> String {
        self.files.iter().find(|(name, _)| name == file).map(|(_, text)| text.clone()).unwrap_or_default()
    }
}

impl Step {
    /// The files that it names.
    fn files(&self) -> Vec<&Path> {
        match &self.command {
            Command::ImportBlocklist(_, file) | Command::Import(file) => vec![file],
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
