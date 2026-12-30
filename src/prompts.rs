//! Ready questions for an AI. It reads what Doorman knows and gives advice, and a person runs the commands.

use std::fmt::{self, Display};

use crate::question::list_of;
use crate::words::for_this_system;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// For the command, such as `doorman prompt blocked`.
    pub name: &'static str,
    pub title: &'static str,
    /// What the answer is good for.
    pub purpose: &'static str,
    /// What the AI reads, each without `doorman` before it.
    pub commands: &'static [&'static str],
    text: &'static str,
}

/// They stand in each prompt, in the place of `{RULES}` and `{KEEP IN MIND}`.
const EVERY_RULE: &str = include_str!("prompts/every-rule.txt");
const EVERY_HINT: &str = include_str!("prompts/every-hint.txt");

impl Prompt {
    pub(crate) const BLOCKED: Self = Self {
        name: "blocked",
        title: "What was blocked, and was it right?",
        purpose: "Finds blocks of the last 30 days that may be mistakes",
        commands: &["log 30 --only-blocked", "rules", "blocklists"],
        text: include_str!("prompts/blocked.txt"),
    };

    pub const ALL: [Self; 6] = [
        Self::BLOCKED,
        Self {
            name: "unusual",
            title: "Is anything unusual?",
            purpose: "Explains programs and connections that most people wouldn’t know",
            commands: &["log 7"],
            text: include_str!("prompts/unusual.txt"),
        },
        Self {
            name: "data",
            title: "What uses my data?",
            purpose: "Shows how to use less",
            commands: &["data", "data hosts", "rules"],
            text: include_str!("prompts/data.txt"),
        },
        Self {
            name: "privacy",
            title: "Who do my apps talk to?",
            purpose: "Finds trackers, and what an app loses without them",
            commands: &["privacy"],
            text: include_str!("prompts/privacy.txt"),
        },
        Self {
            name: "rules",
            title: "Are my rules still right?",
            purpose: "Finds rules that nobody needs any more, or that allow too much",
            commands: &["rules --uses", "profiles", "blocklists"],
            text: include_str!("prompts/rules.txt"),
        },
        Self {
            name: "mobile",
            title: "What should connect with mobile data?",
            purpose: "Suggests a profile for a hotspot or a dongle",
            commands: &["data hosts", "rules", "profiles"],
            text: include_str!("prompts/mobile.txt"),
        },
    ];

    /// To paste into a chat, or to follow for an AI that can use Terminal.
    pub fn text(&self) -> String {
        let commands: Vec<String> = self.commands.iter().map(|command| format!("\"doorman {command}\"")).collect();
        let first = format!("Start with \"doorman help all\", then read {}.", list_of(&commands));
        let rules = EVERY_RULE.replace("{COMMANDS}", &first);
        let text = self.text.replace("{RULES}", rules.trim_end()).replace("{KEEP IN MIND}", EVERY_HINT.trim_end());
        for_this_system(&text).into_owned()
    }
}

/// For the command: what there is, and how to see one.
pub fn prompts_text() -> String {
    let line = |Prompt { name, title, purpose, .. }: Prompt| format!("{name:8} {title}\n         {purpose}\n");
    let list: String = Prompt::ALL.into_iter().map(line).collect();
    let advice = "Paste one into a chat with an AI: doorman prompt blocked | pbcopy\n\
        If the AI can't use Terminal, add your data: doorman prompt blocked --with-data | pbcopy\n";
    format!("{list}\n{}", for_this_system(advice))
}

impl Display for Prompt {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self.name)
    }
}
