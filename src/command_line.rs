//! Commands as text, the way people type them in a terminal and paste them into it.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex_lite::{Captures, Regex};
use shell_words::ParseError;

use crate::AppPath;

/// Takes a command apart. In a path of Windows, a backslash is only a backslash.
pub(crate) fn split(command: &str) -> Result<Vec<String>, ParseError> {
    // Until the next space, or in quotes until they end.
    static PATHS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(^|\s)([A-Za-z]:|\\)\\\S*|"([A-Za-z]:|\\)\\[^"]*"#).unwrap());
    let command = PATHS.replace_all(command, |path: &Captures| path[0].replace('\\', r"\\"));
    shell_words::split(&command)
}

/// Puts a word into quotes if it needs some. PowerShell and the older command prompt of Windows both take double ones.
pub(crate) fn quote(word: &str) -> Cow<'_, str> {
    let is_path_of_windows = AppPath::is_begun_by(word) && !word.starts_with('/');
    if !is_path_of_windows {
        return shell_words::quote(word);
    }
    let is_plain = |letter: char| letter.is_alphanumeric() || r":\._-~".contains(letter);
    if word.chars().all(is_plain) { word.into() } else { format!("\"{word}\"").into() }
}

pub(crate) fn join(words: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    words.into_iter().map(|word| quote(word.as_ref()).into_owned()).collect::<Vec<_>>().join(" ")
}
