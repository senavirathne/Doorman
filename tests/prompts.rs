//! The ready questions for an AI. It follows them to the letter, so every command in them has to be right.

use doorman::{Options, Prompt, command_line};

/// The commands in a text, such as in `such as: doorman off, or: doorman on`.
fn commands(text: &str) -> Vec<Vec<String>> {
    let parts = text.lines().flat_map(|line| line.split(": doorman ").skip(1));
    let command = |part: &str| command_line::split(part.split(", or").next().unwrap().split(", and").next().unwrap());
    parts.map(|part| command(part).unwrap()).collect()
}

#[test]
fn an_ai_only_reads() {
    for prompt in Prompt::ALL {
        let text = prompt.text();
        assert!(text.contains("- Only read. Change nothing.") && !text.contains(['{', '}']), "{text}");
        assert!(text.contains("- Start with \"doorman help all\", then read \"doorman "), "{text}");
        for command in prompt.commands {
            assert!(text.contains(&format!("\"doorman {command}\"")), "{command} in {text}");
            let step = Options::parse(command.split(' ').collect::<Vec<_>>()).unwrap().step;
            assert!(!step.command.is_change(), "{command}");
        }
    }
}

#[test]
fn the_examples_in_it_are_commands() {
    for prompt in Prompt::ALL {
        let text = prompt.text();
        let commands = commands(&text);
        assert!(!commands.is_empty(), "{text}");
        for command in commands {
            assert!(Options::parse(&command).unwrap().step.command.is_change(), "{command:?}");
        }
    }
}
