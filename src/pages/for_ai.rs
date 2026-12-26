//! The page with a text for an AI. People read it before it goes to the clipboard. What they have read is what they copy,
//! whatever connects meanwhile.

use std::io;

use maud::{Html, html};

use super::connections::Selection;
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, page_address, problem_note};
use crate::{Exported, Filter, Mode, Prompt, Summary, columns, csv, is_browser, question_for_ai, size};

/// More would make the page slow.
const ROWS_SHOWN: usize = 1_000;
/// Some AIs take no more in a chat.
const LONG: usize = 100_000;

/// What someone may copy.
pub(super) struct Draft {
    content: Content,
    /// The page that it belongs to.
    back: String,
}

enum Content {
    Connections {
        filter: Filter,
        rows: Vec<Summary>,
    },
    /// A question with data, as the command prints it.
    Question(String),
}

/// What to leave out.
#[derive(Clone, Copy, Default)]
struct Without {
    browsers: bool,
    addresses: bool,
}

impl Without {
    fn of(query: &Query) -> Self {
        let is_without = |key: &str| query.text(key) == Some("no");
        Self { browsers: is_without("browsers"), addresses: is_without("addresses") }
    }

    fn address(self, change: &[(&'static str, &'static str)]) -> String {
        let all = [("browsers", self.browsers), ("addresses", self.addresses)];
        let without = all.into_iter().filter(|(_, is_without)| *is_without).map(|(key, _)| (key, "no"));
        page_address([("for-ai", "")].into_iter().chain(without).chain(change.iter().copied()))
    }
}

impl<D: Desktop> Pages<D> {
    pub(super) fn draft_connections(&self, query: &Query) -> io::Result<()> {
        let selection = Selection::of(query, self.settings().speed_unit);
        let rows = self.found_lines(&selection)?.unwrap_or_default();
        let back = selection.address(None);
        self.for_ai.replace(Some(Draft { content: Content::Connections { filter: selection.filter, rows }, back }));
        Ok(())
    }

    pub(super) fn draft_question(&self, prompt: &Prompt) -> Result<(), String> {
        let text = self.desktop.output(&["prompt", prompt.name, "--with-data"])?;
        self.for_ai.replace(Some(Draft { content: Content::Question(text), back: "?terminal".to_string() }));
        Ok(())
    }

    /// Without a wish to copy it, this does nothing. Only the rows in the text count as exported.
    pub(super) fn copy_for_ai(&self, query: &Query) -> Result<(), String> {
        let draft = self.for_ai.borrow();
        let Some(draft) = draft.as_ref().filter(|_| query.has("copy")) else { return Ok(()) };
        match &draft.content {
            Content::Question(text) => self.desktop.copy(text),
            Content::Connections { filter, rows } => {
                let (filter, rows) = Without::of(query).apply(filter, rows);
                self.desktop.copy(&(question_for_ai(&filter) + &csv(&filter, &rows, self.desktop.countries())));
                Exported::new(self.desktop.folder()).add(&rows).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    pub(super) fn for_ai_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let draft = self.for_ai.borrow();
        let is_question = matches!(&*draft, Some(Draft { content: Content::Question(_), .. }));
        let page = if is_question { Page::Terminal } else { Page::Connections };
        let is_copied = query.has("copy") && problem.is_none();
        Ok(html! {
            (navigation(&self.profiles.list()?, &page))
            main {
                h1 { "Copy for an AI" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @match &*draft {
                    None => {
                        p { "There is nothing to copy any more." }
                        div.buttons { a.button href="?connections" { "Connections" } }
                    }
                    Some(Draft { content: Content::Question(text), back }) => {
                        p { "This is what the AI gets once you paste it into a chat. It says which sites you visited." }
                        (text_of(text, is_copied.then(|| "Copied. Paste it into a chat with an AI.".to_string())))
                        (buttons(back, is_copied, "Copy", &Without::default().address(&[("copy", "")])))
                    }
                    Some(Draft { content: Content::Connections { filter, rows }, back }) => {
                        (self.connections_for_ai(filter, rows, back, Without::of(query), is_copied))
                    }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    fn connections_for_ai(
        &self,
        filter: &Filter,
        all: &[Summary],
        back: &str,
        without: Without,
        is_copied: bool,
    ) -> Html {
        let countries = self.desktop.countries();
        let (filter, rows) = without.apply(filter, all);
        let (question, table) = (question_for_ai(&filter), csv(&filter, &rows, countries));
        let length = question.len() + table.len();
        let shown = if rows.len() > ROWS_SHOWN { &csv(&filter, &rows[..ROWS_SHOWN], countries) } else { &table };
        let browsers = all.iter().filter(|row| is_browser(&row.latest.program)).count();
        let count = if rows.len() == 1 { "1 row".to_string() } else { format!("{} rows", rows.len()) };
        let copied = if rows.len() == 1 { "it" } else { "them" };
        html! {
            @if all.is_empty() {
                p { "There are no connections to copy." }
                div.buttons { a.button href=(back) { "Back" } }
            } @else {
                p { "This is what the AI gets once you paste it into a chat. It says which sites you visited, and when." }
                p {
                    strong { (count) } ", " (size(length as u64)) ". Each has: " (columns(&filter).join(", ")) "."
                    @if length > LONG { " If that is too much for the AI, save it as a file and attach that." }
                }
                div.options {
                    @if browsers > 0 {
                        (option("Hide web browsers", &format!("{browsers} of the rows are theirs"), without.browsers,
                            Without { browsers: !without.browsers, ..without }))
                    }
                    (option("Remove paths and IP addresses", "Names of programs and sites stay", without.addresses,
                        Without { addresses: !without.addresses, ..without }))
                }
                details { summary { "The question for the AI" } pre { (question) } }
                (text_of(shown, is_copied.then(|| format!("Copied {count}. Paste {copied} into a chat with an AI."))))
                @if rows.len() > ROWS_SHOWN { p { "The page shows the first " (ROWS_SHOWN) " rows. The text has all of them." } }
                @if rows.is_empty() { p { "Nothing is left to copy." } }
                (buttons(back, is_copied || rows.is_empty(), &format!("Copy {count}"), &without.address(&[("copy", "")])))
            }
        }
    }
}

impl Without {
    fn apply(self, filter: &Filter, rows: &[Summary]) -> (Filter, Vec<Summary>) {
        let is_wanted = |row: &&Summary| !(self.browsers && is_browser(&row.latest.program));
        let filter = Filter { without_addresses: self.addresses, ..filter.clone() };
        (filter, rows.iter().filter(is_wanted).cloned().collect())
    }
}

fn option(label: &str, note: &str, is_on: bool, other: Without) -> Html {
    html! {
        label.option {
            a.switch role="checkbox" aria-checked=(is_on) aria-label=(label) href=(other.address(&[])) {}
            span { (label) small { (note) } }
        }
    }
}

fn text_of(text: &str, copied: Option<String>) -> Html {
    html! {
        pre.text tabindex="0" role="region" aria-label="The text" { (text) }
        @if let Some(copied) = copied { p.note role="status" { (copied) } }
    }
}

fn buttons(back: &str, is_done: bool, label: &str, copy: &str) -> Html {
    html! {
        div.buttons {
            @if is_done { a.button href=(back) { "Done" } }
            @else {
                a.button.cancel href=(back) { "Cancel" }
                a.button.main href=(copy) { (label) }
            }
        }
    }
}
