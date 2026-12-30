//! What Doorman asks about a connection that no rule covers.

use form_urlencoded::Serializer;

use crate::words::PC;
use crate::{Action, Answer, AppPath, Connection, Destination, Origin, Scope, Signer, SignerQuestion, short_names};

/// It has two buttons, to block and to allow, and maybe a list of what that is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub text: String,
    /// The app that it is about, for its icon.
    pub program: AppPath,
    pub choices: Vec<(String, Scope)>,
}

impl Alert {
    pub fn new(connection: &Connection, origin: &Origin, signer: &Signer) -> Self {
        let host = Destination::of(connection).host;
        let choices = vec![
            (format!("Always, for {host}"), Scope::Host),
            ("Always, for every address".to_string(), Scope::Everything),
            ("For an hour, for every address".to_string(), Scope::Hour),
            ("Until it quits, for every address".to_string(), Scope::Quit),
            (format!("Until the {PC} restarts, for every address"), Scope::Restart),
            ("Only this time".to_string(), Scope::Now),
        ];
        let title = format!("“{}” wants to connect to {host}", connection.app.name());
        let mut text = connection.app.to_string();
        if !origin.started_by.is_empty() {
            text += &format!("\nStarted by {}", short_names(&origin.started_by));
        }
        text += &format!("\nSigned by {}\n\n{}", signer.label(), connection.address);
        Self { title, text, program: connection.app.clone(), choices }
    }

    /// Whether an app may use its rules although somebody else has signed it now, or although the system can't say who.
    pub fn about_signer(app: &AppPath, before: &Signer, now: &Signer) -> Self {
        let SignerQuestion { title, text } = SignerQuestion::new(app, before, now);
        let title = title.trim_start_matches("Doorman: ").to_string();
        Self { title, text, program: app.clone(), choices: Vec::new() }
    }

    /// On one line, for a program that shows it.
    pub fn encode(&self) -> String {
        let mut pairs = Serializer::new(String::new());
        pairs.append_pair("title", &self.title).append_pair("text", &self.text);
        pairs.append_pair("program", self.program.as_str());
        pairs.extend_pairs(self.choices.iter().map(|(label, _)| ("choice", label)));
        pairs.finish()
    }

    /// Without what the choices mean, because only the firewall needs that. None without a program.
    pub fn decode(line: &str) -> Option<Self> {
        let (mut title, mut text, mut program, mut choices) = (String::new(), String::new(), None, Vec::new());
        for (key, value) in form_urlencoded::parse(line.as_bytes()).into_owned() {
            match key.as_str() {
                "title" => title = value,
                "text" => text = value,
                "program" => program = value.parse().ok(),
                "choice" => choices.push((value, Scope::Now)),
                _ => {}
            }
        }
        Some(Self { title, text, program: program?, choices })
    }

    /// What the program writes for a button and the place of the choice.
    pub fn reply(action: Action, choice: usize) -> String {
        format!("{action} {choice}")
    }

    /// What the firewall makes of that. None if nobody has decided.
    pub fn answer(&self, reply: &str) -> Option<Answer> {
        let (action, choice) = reply.split_once(' ')?;
        let action = action.parse().ok()?;
        let choice: usize = choice.parse().ok()?;
        let scope = if self.choices.is_empty() { Scope::Now } else { self.choices.get(choice)?.1 };
        Some(Answer { action, scope })
    }
}
