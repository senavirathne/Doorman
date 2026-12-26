//! What is worth a look, in both modes: the page of a single warning, where its notification leads, and a list of all.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::why::{self, Card, Way, latest};
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, state};
use crate::{Action, App, Contact, Dismissed, Mode, Moment, ProfileName, Rule, Rules, Warning, WarningKind, Warnings};

/// So many of them fit on a page that someone still reads.
const WARNINGS: usize = 12;
/// How long the simple window goes on without another look at the log.
const MINUTES_BETWEEN_LOOKS: i64 = 5;

/// What the simple window knows about warnings.
#[derive(Default)]
pub(super) enum Known {
    /// A long log takes a while, and nobody should wait for the window.
    #[default]
    NotYet,
    /// The page that follows has a look.
    Soon,
    Since(Moment, Vec<Warning>),
}

fn address(key: &str, change: &[(&str, &str)]) -> String {
    let query = [("warning", key)].into_iter().chain(change.iter().copied());
    format!("?{}", Serializer::new(String::new()).extend_pairs(query).finish())
}

impl Warning {
    /// Of its page in the window. A notification leads there.
    pub fn address(&self) -> String {
        address(&self.key(), &[])
    }

    /// What it is about, at a glance.
    fn status(&self) -> &'static str {
        match self.kind {
            WarningKind::Imitation => "Looks like another site",
            WarningKind::Scam => "On a list against scams",
            WarningKind::Mistake => "Possible mistake in a list",
            WarningKind::Unverified => "Nobody can confirm who made this",
            WarningKind::Unusual => "Unusual, but often harmless",
        }
    }
}

impl<D: Desktop> Pages<D> {
    /// Does what the page of a warning asks for. Without a change to make, this does nothing.
    pub(super) fn change_warning(&self, query: &Query) -> Result<(), String> {
        self.change_contact(query)?;
        self.change_why(query)
    }

    /// Without those that someone has dismissed, and without any if someone has switched them off.
    pub(super) fn open_warnings(&self, all: Vec<Warning>) -> Vec<Warning> {
        match self.settings().warnings {
            Warnings::Off => Vec::new(),
            _ => Dismissed::new(self.desktop.folder()).leave_out(all),
        }
    }

    /// For the simple window, which loads again every second. It can miss what is new for some minutes.
    pub(super) fn known_warnings(&self) -> io::Result<Vec<Warning>> {
        if self.settings().warnings == Warnings::Off {
            return Ok(Vec::new());
        }
        let now = self.desktop.now();
        let known = self.warnings.replace(Known::NotYet); // another page doesn't wait for this one meanwhile
        let (since, all) = match known {
            Known::NotYet => {
                self.warnings.replace(Known::Soon);
                return Ok(Vec::new());
            }
            Known::Since(since, all) if now.minutes_since(since) < MINUTES_BETWEEN_LOOKS => (since, all),
            _ => (now, self.all_warnings(&self.rules(&self.profiles.current()?)?).1),
        };
        self.warnings.replace(Known::Since(since, all.clone()));
        Ok(self.open_warnings(all))
    }

    fn all_warnings(&self, rules: &Rules) -> (Vec<Contact>, Vec<Warning>) {
        let contacts = self.contacts(&self.tallies().unwrap_or_default(), rules);
        let warnings = Warning::all(&contacts, self.desktop.now().day);
        (contacts, warnings)
    }

    /// Without a key, all that are open.
    pub(super) fn warning_page(&self, query: &Query, mode: Mode, problem: Option<String>) -> io::Result<Html> {
        let is_simple = mode == Mode::Simple;
        let profile = self.profiles.current()?;
        let rules = self.rules(&profile)?;
        let (contacts, all) = self.all_warnings(&rules);
        self.warnings.replace(Known::Since(self.desktop.now(), all.clone()));
        let open = self.open_warnings(all.clone());
        let key = query.text("warning").filter(|key| !key.is_empty());
        let back = if is_simple { "?" } else { "?privacy" };
        let others = open.iter().filter(|warning| Some(warning.key().as_str()) != key).count();
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &Page::Privacy)) }
            main.simple[is_simple] {
                h1 { "Worth a look" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(key) = key {
                    (self.single_warning(key, &contacts, &all, &rules, &profile, (back, query.has("ask"))))
                    @if others > 0 { p { a.quiet href="?warning" { "Review " (count(others, "other ")) } } }
                } @else {
                    @if open.is_empty() { p { "No warning is open." } }
                    (worth_a_look(&open, "warning"))
                    div.buttons { a.button href=(back) { "Done" } }
                }
                (mode_switch(mode, false))
            }
        })
    }

    /// The log can have nothing about it any more, or someone has dealt with it.
    fn single_warning(
        &self,
        key: &str,
        contacts: &[Contact],
        all: &[Warning],
        rules: &Rules,
        profile: &ProfileName,
        (back, has_asked): (&str, bool),
    ) -> Html {
        let Some((app, to)) = Warning::subject(key) else { return problem_note("There is no such warning.") };
        let warning = all.iter().find(|warning| warning.key() == key);
        let contact =
            to.as_ref().and_then(|to| contacts.iter().find(|contact| contact.app == app && contact.to == *to));
        let pair = to.as_ref().map(|to| [("app", app.to_string()), ("to", to.to_string())]);
        let base = address(key, &pair.iter().flatten().map(|(key, value)| (*key, value.as_str())).collect::<Vec<_>>());
        let way = Way { base: &base, back, has_asked };
        let dismissal = warning.map(|warning| self.dismissal(warning, &way));
        if let Some((contact, block)) = contact.and_then(|contact| Some((contact, contact.block.as_ref()?))) {
            return self.explained(contact, block, rules, profile, &way, dismissal);
        }
        let title = to.as_ref().map_or(app.name().to_string(), |to| to.host.label());
        let subtitle = if to.is_some() { why::subtitle(&app, profile) } else { app.to_string() };
        let Some(warning) = warning else {
            let what = to.and_then(|to| {
                let action = state(rules, &self.listed([(&App::At(app.clone()), &to)]), &App::At(app.clone()), &to)?;
                let verb = if action == Action::Block { "blocks" } else { "allows" };
                Some(format!(" Doorman {verb} {to} for {} now.", app.name()))
            });
            let text = format!("This warning is no longer open.{}", what.unwrap_or_default());
            let actions = html! { a.button href=(back) { "Done" } };
            return Card { app: &app, title, subtitle, status: None, dismissal: None, text, facts: html! {}, actions }
                .show();
        };
        let actions = html! {
            a.button href=(back) { "Done" }
            @if let Some(Rule { app, destination, .. }) = warning.rule() {
                a.button href=(way.with(&[("block-app", &app.to_string()), ("to", &destination.to_string())])) {
                    @if app == App::Any { "Block in every app…" } @else { "Block this app…" }
                }
            }
        };
        let facts = html! {
            @if let Some(contact) = contact {
                dl.facts { dt { "Contacted" } dd { (why::times(contact.allowed)) (latest(contact.latest, self.desktop.now())) } }
            }
        };
        let status = Some(("review", warning.status().to_string()));
        Card { app: &app, title, subtitle, status, dismissal, text: warning.text.clone(), facts, actions }.show()
    }

    /// Whoever dismisses a warning only stops hearing of it. What an app may do stays the same.
    pub(super) fn dismissal(&self, warning: &Warning, way: &Way) -> Html {
        let key = warning.key();
        let is_dismissed = Dismissed::new(self.desktop.folder()).has(&key);
        html! {
            @if is_dismissed {
                span { "You have dismissed this warning. " a.quiet href=(way.with(&[("restore", &key)])) { "Restore warning" } }
            } @else {
                a.quiet href=(way.with(&[("dismiss", &key)])) { "Dismiss warning" }
            }
        }
    }
}

/// Such as `1 warning` or `2 other warnings`.
pub(super) fn count(number: usize, which: &str) -> String {
    format!("{number} {which}warning{}", if number == 1 { "" } else { "s" })
}

/// Each with what someone can do about it, on this page. What is only an experiment comes last.
pub(super) fn worth_a_look(warnings: &[Warning], page: &str) -> Html {
    let (unusual, others): (Vec<&Warning>, Vec<&Warning>) =
        warnings.iter().partition(|warning| warning.kind == WarningKind::Unusual);
    html! {
        @if !others.is_empty() {
            @if page != "warning" { h2.section { "Worth a look" } }
            ul.contacts { @for warning in others.iter().take(WARNINGS) { (line(warning, page)) } }
            @if others.len() > WARNINGS { p { "And " (others.len() - WARNINGS) " more, once you have dealt with these" } }
        }
        @if !unusual.is_empty() {
            h2.section { "Unusual" }
            p { "This is an experiment. Most of it is harmless." }
            ul.contacts { @for warning in unusual.iter().take(WARNINGS) { (line(warning, page)) } }
        }
    }
}

fn line(warning: &Warning, page: &str) -> Html {
    let title = warning.title();
    let link = |change: &[(&str, &str)]| {
        let query = [(page, "")].into_iter().chain(change.iter().copied());
        format!("?{}", Serializer::new(String::new()).extend_pairs(query).finish())
    };
    html! {
        li {
            img src=(icon("app", warning.app.as_str())) alt="" width="28" height="28";
            span.app { strong { (title) } small { (warning.text) } }
            @match (warning.rule(), &warning.to) {
                (Some(Rule { app, destination, .. }), _) => {
                    a.button aria-label={ "Block " (title) } href=(link(&[("block-app", &app.to_string()), ("to", &destination.to_string())])) { "Block…" }
                }
                (None, Some(to)) if warning.kind != WarningKind::Unusual => {
                    a.button aria-label={ "Why was " (to) " blocked for " (warning.app.name()) "?" } href={ (why::link(&warning.app, to)) "&from=" (page) } { "Why?" }
                }
                _ => {}
            }
            a.quiet aria-label={ "Dismiss: " (title) } href=(link(&[("dismiss", &warning.key())])) { "Dismiss" }
        }
    }
}
