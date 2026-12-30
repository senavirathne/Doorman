//! What the longer texts say on Windows. They are written for a Mac.

use doorman::{HELP, LIST_FORMAT, Prompt, SHORT_HELP, for_windows, prompts_text};
use regex_lite::Regex;

fn texts() -> Vec<String> {
    let texts = [HELP.clone(), SHORT_HELP.clone(), LIST_FORMAT.clone(), prompts_text()];
    texts.into_iter().chain(Prompt::ALL.map(|prompt| prompt.text())).collect()
}

#[test]
fn nothing_on_windows_speaks_of_a_mac() {
    let of_mac = r"\bMacs?\b|macOS|\bsudo\b|/Applications|/usr/|\bTerminal\b|menu bar|Finder|(for the|with your) fingerprint|pbcopy";
    let of_mac = Regex::new(of_mac).unwrap();
    for text in texts() {
        let text = for_windows(&text);
        assert_eq!(text.lines().find(|line| of_mac.is_match(line)), None);
    }
}

/// Otherwise the table keeps words that no text has any more. A build for Windows has only the new ones.
#[test]
#[cfg(unix)]
fn every_word_in_the_table_is_in_a_text() {
    let pages = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/pages")).unwrap().flatten();
    let pages = pages.filter_map(|page| std::fs::read_to_string(page.path()).ok()).collect::<String>();
    let texts = texts().concat() + &pages + include_str!("../src/pages.rs");
    for (mac, _) in doorman::WORDS_ON_WINDOWS {
        assert!(texts.contains(mac), "{mac}");
    }
}
