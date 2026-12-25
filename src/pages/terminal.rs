//! The page about the command and AIs: which apps an AI may restrict, and what it has changed.

use std::collections::BTreeSet;
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note};
use crate::{AiApps, AiChange, AiChanges, AppPath, HELP, Mode, Moment, Prompt};

/// What people may want to try first.
const EXAMPLES: [(&str, &str); 5] = [
    ("See what happens now", "doorman status"),
    ("Block a site for some time", "doorman block \"*\" site:facebook.com until 18:00"),
    ("Make videos smaller", "doorman slow streaming to 1.1 Mbit/s"),
    ("Stop everything after 1 GB", "doorman limit Default 1 GB for 24 h"),
    ("See more commands", "doorman help"),
];

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this does nothing.
    pub(super) fn change_scope(&self, query: &Query) -> Result<(), String> {
        if query.has("copy") {
            self.desktop.copy(&guide_for_ai());
        }
        if let Some(prompt) = prompt(query) {
            let text = if query.has("with-data") {
                self.desktop.output(&["prompt", prompt.name, "--with-data"])?
            } else {
                prompt.text()
            };
            self.desktop.copy(&text);
        }
        if query.has("undo") {
            return self.change_at_once(query);
        }
        let picked = if query.has("pick") { self.desktop.choose_app() } else { None };
        if let Some(app) = picked.or_else(|| query.get("ai-app")) {
            if query.text("set") == Some("off") {
                return self.request(&[&"remove-ai-app", &app]);
            }
            return self.request(&[&"add-ai-app", &app]);
        }
        Ok(())
    }

    pub(super) fn terminal_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let rules = self.profiles.file_in_use();
        let chosen = AiApps::new(rules).list()?;
        let used = self.desktop.activity().unwrap_or_default().data.into_iter().map(|data| data.app);
        let used = used.filter(|app| !app.is_part_of_macos() && !chosen.contains(app));
        let mut others: Vec<AppPath> = used.collect::<BTreeSet<_>>().into_iter().collect();
        others.sort_by_key(|app| app.name().to_lowercase());
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Terminal))
            main {
                h1 { "Terminal and AI" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if query.has("copy") { p.note role="status" { "Copied. Paste it into a chat with an AI, and say what you want." } }
                p { "An AI can set up Doorman for you. macOS shows you each change, and you approve it with your fingerprint or password." }
                ol.steps {
                    li { "Copy the instructions for the AI. " a.button href="?terminal&copy" { "Copy the instructions" } }
                    li { "Paste them into a chat with the AI." }
                    li { "Say what you want, such as “use less data for videos”." }
                    li { "Paste the answer into Terminal." }
                }
                p { "Can your AI use Terminal by itself? Then tell it: “Read doorman help all.”" }
                h2.section { "Questions for an AI" }
                @if prompt(query).is_some() && problem.is_none() {
                    p.note role="status" {
                        "Copied. Paste it into a chat with an AI."
                        @if query.has("with-data") { " It says which sites you visited, so read it first." }
                    }
                }
                p { "An AI can also explain what Doorman has seen. It gives advice, and changes nothing." }
                ul {
                    @for prompt in Prompt::ALL {
                        li {
                            span.app { strong { (prompt.title) } small { (prompt.purpose) } }
                            a.quiet aria-label={ "Copy: " (prompt.title) } href={ "?terminal&prompt=" (prompt) } { "Copy" }
                            a.quiet aria-label={ "Copy with my data: " (prompt.title) } href={ "?terminal&with-data&prompt=" (prompt) } { "Copy with my data" }
                        }
                    }
                }
                p { "An AI that can use Terminal reads your data itself. For all others, click “Copy with my data”." }
                h2.section { "Without asking you" }
                p { "An AI may block or slow down these apps at once. It can never allow anything, and you can take back each change." }
                p { "Every other program can do that too. So leave out what protects you, such as a virus scanner." }
                ul data-list="sorted" { @for app in &chosen { (entry(app, true)) } }
                @if !others.is_empty() {
                    details.section open[chosen.is_empty() || query.has("ai-app")] {
                        summary { @if chosen.is_empty() { "Choose from your apps" } @else { "Other apps" } }
                        ul data-list="sorted" { @for app in &others { (entry(app, false)) } }
                    }
                }
                div.buttons { a.button href="?terminal&pick" { "Another app…" } }
                (self.ai_changes("changes", "What an AI has changed", |change| undo("?terminal&", change))?)
                h2.section { "Commands for Terminal" }
                ul {
                    @for (purpose, command) in EXAMPLES { li { span.app { (purpose) } code { (command) } } }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// What programs have changed without an approval, to take it back. Nothing if there is nothing.
    pub(super) fn ai_changes(&self, id: &str, title: &str, undo: impl Fn(&str) -> String) -> io::Result<Html> {
        let changes = AiChanges::new(self.profiles.file_in_use()).list()?;
        let now = self.desktop.now();
        Ok(html! {
            @if !changes.is_empty() {
                section id=(id) {
                    h2.section { (title) }
                    ul.card data-list="sorted" {
                        @for change in changes.iter().rev() {
                            li data-key=(change.line) {
                                span.app { strong { (change.text()) } small { (origin(change, now)) } }
                                a.quiet aria-label={ "Take back: " (change.text()) } href=(undo(&change.line.to_string())) { "Take back" }
                            }
                        }
                    }
                    @if changes.len() > 1 { div.buttons { a.button href=(undo("all")) { "Take all back" } } }
                }
            }
        })
    }
}

/// Takes back a change, or all of them. The start is that of the page to show afterwards.
pub(super) fn undo(start: &str, change: &str) -> String {
    start.to_string() + &Serializer::new(String::new()).append_pair("undo", change).finish()
}

fn prompt(query: &Query) -> Option<Prompt> {
    Prompt::ALL.into_iter().find(|prompt| query.text("prompt") == Some(prompt.name))
}

fn origin(change: &AiChange, now: Moment) -> String {
    format!("By {}, {}, in the profile {}", change.program(), change.when.brief(now), change.profile)
}

fn entry(app: &AppPath, is_chosen: bool) -> Html {
    let set = if is_chosen { "off" } else { "on" };
    let query = Serializer::new(String::new()).append_pair("ai-app", app.as_str()).append_pair("set", set).finish();
    html! {
        li data-key=(app) {
            img src=(icon("app", app.as_str())) alt="" width="24" height="24" loading="lazy";
            span.app { (app.name()) }
            a.switch role="checkbox" aria-checked=(is_chosen) aria-label={ "An AI may restrict " (app.name()) } href={ "?terminal&" (query) } {}
        }
    }
}

/// For an AI in a chat, which can't run commands itself.
fn guide_for_ai() -> String {
    format!(
        "On my Mac, the firewall Doorman decides which apps may connect to the internet. This is the help of its \
        command for Terminal. When I say what I want, answer with the commands for it, so that I can paste them into \
        Terminal. Put several into one “doorman do”, because macOS asks me before each command. Explain in one short \
        sentence what they do, in words that I understand without knowing about networks.\n\n{HELP}"
    )
}
