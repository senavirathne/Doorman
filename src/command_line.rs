//! Commands as text, the way people type them in a terminal and paste them into it.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex_lite::{Captures, Regex};
use shell_words::ParseError;

use crate::AppPath;

/// Takes a command apart. In a path of Windows, a backslash is only a backslash.
pub fn split(command: &str) -> Result<Vec<String>, ParseError> {
    // Until the next space, or in quotes until they end.
    static PATHS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(^|\s)([A-Za-z]:|\\)\\\S*|"([A-Za-z]:|\\)\\[^"]*"#).unwrap());
    let command = PATHS.replace_all(command, |path: &Captures| path[0].replace('\\', r"\\"));
    shell_words::split(&command)
}

/// Puts a word into quotes if it needs some. PowerShell and the older command prompt of Windows both take double ones.
pub fn quote(word: &str) -> Cow<'_, str> {
    let is_path_of_windows = AppPath::is_begun_by(word) && !word.starts_with('/');
    if !is_path_of_windows {
        return shell_words::quote(word);
    }
    let is_plain = |letter: char| letter.is_alphanumeric() || r":\._-~".contains(letter);
    if word.chars().all(is_plain) { word.into() } else { format!("\"{word}\"").into() }
}

/// What a program on Windows gets when it starts. It takes that apart itself, and nearly all do so in the same way: a backslash
/// is only a backslash, except in front of a quotation mark.
pub fn join_for_windows(words: &[&str]) -> String {
    let quote = |word: &&str| {
        if !word.is_empty() && !word.contains([' ', '\t', '"']) {
            return word.to_string();
        }
        let (mut quoted, mut backslashes) = ("\"".to_string(), 0);
        for letter in word.chars() {
            if letter == '"' {
                quoted += &"\\".repeat(backslashes + 1);
            }
            backslashes = if letter == '\\' { backslashes + 1 } else { 0 };
            quoted.push(letter);
        }
        quoted + &"\\".repeat(backslashes) + "\""
    };
    words.iter().map(quote).collect::<Vec<_>>().join(" ")
}

pub fn join(words: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    words.into_iter().map(|word| quote(word.as_ref()).into_owned()).collect::<Vec<_>>().join(" ")
}
