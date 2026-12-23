//! The page about the command and AIs: which apps an AI may restrict, and what it has changed.

use std::collections::BTreeSet;
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note};
use crate::{AiApps, AiChange, AiChanges, AppPath, HELP, Mode, Moment};

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this does nothing.
    pub(super) fn change_scope(&self, query: &Query) -> Result<(), String> {
        if query.has("copy") {
            self.desktop.copy(&guide_for_ai());
        }
        if query.has("undo") {
            return self.change_at_once(query);
        }
        let picked = if query.has("pick") { self.desktop.choose_app() } else { None };
        if let Some(app) = picked.or_else(|| query.get("ai-app")) {
            if query.text("set") == Some("off") {
                let purpose = format!("no longer let programs restrict {} without a password", app.name());
                return self.change_profiles(&purpose, &[&"remove-ai-app", &app]);
            }
            let purpose = format!("let every program, and so an AI, restrict {} without a password", app.name());
            return self.change_profiles(&purpose, &[&"add-ai-app", &app]);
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
                p { "Everything in this window also works in Terminal, with the command " code { "doorman" } ". So an AI can set up Doorman for you:" }
                ul {
                    li { span.app { strong { "In a chat" } small { "Copy the guide into the chat, and say what you want. The AI answers with commands, which you paste into Terminal." } } }
                    li { span.app { strong { "In Terminal" } small { "Tell an AI that runs commands, such as Claude Code, to read “doorman help” first. When it changes something, macOS shows you the change and asks for your password." } } }
                }
                div.buttons { a.button href="?terminal&copy" { "Copy the guide for an AI" } }
                h2.section { "Without your password" }
                p { "An AI may restrict the apps that you switch on here: block them, slow them down, or block a site when it gets too fast. It can never allow anything, or change what you have set yourself. Doorman tells you about each change, and you can take it back." }
                p { "Doorman can’t tell an AI from other programs. So leave out what protects you, such as a virus scanner." }
                ul { @for app in &chosen { (entry(app, true)) } }
                @if !others.is_empty() {
                    details.section open[chosen.is_empty() || query.has("ai-app")] {
                        summary { @if chosen.is_empty() { "Choose from your apps" } @else { "Other apps" } }
                        ul { @for app in &others { (entry(app, false)) } }
                    }
                }
                div.buttons { a.button href="?terminal&pick" { "Another app…" } }
                (self.ai_changes("changes", "What an AI has changed", |change| undo("?terminal&", change))?)
                h2.section { "All commands" }
                pre { (HELP) }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// What programs have changed without the password, to take it back. Nothing if there is nothing.
    pub(super) fn ai_changes(&self, id: &str, title: &str, undo: impl Fn(&str) -> String) -> io::Result<Html> {
        let changes = AiChanges::new(self.profiles.file_in_use()).list()?;
        let now = self.desktop.now();
        Ok(html! {
            @if !changes.is_empty() {
                section id=(id) {
                    h2.section { (title) }
                    ul.card {
                        @for change in changes.iter().rev() {
                            li {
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

fn origin(change: &AiChange, now: Moment) -> String {
    format!("By {}, {}, in the profile {}", change.program(), change.when.brief(now), change.profile)
}

fn entry(app: &AppPath, is_chosen: bool) -> Html {
    let set = if is_chosen { "off" } else { "on" };
    let query = Serializer::new(String::new()).append_pair("ai-app", app.as_str()).append_pair("set", set).finish();
    html! {
        li {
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
        Terminal. Explain in a sentence what they do.\n\n{HELP}"
    )
}
