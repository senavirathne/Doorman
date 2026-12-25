//! The reports about whom each app has contacted, and what is worth a look in them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::why::{self, DAYS};
use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note};
use crate::{
    Action, App, AppPath, Contact, Day, Destination, Dismissed, Mode, Ownership, Relation, Rule, Signatures, Source,
    Warning, WarningKind, Warnings, is_browser, size,
};

/// So many of them fit on a page that someone still reads.
const WARNINGS: usize = 12;
const CONTACTS: usize = 40;
/// Whatever an app has contacted for the first time in these days is new.
const DAYS_OF_NEW: i64 = 7;

/// The kinds of hosts, with what people should know about each.
const SECTIONS: [(Relation, &str, &str); 4] = [
    (Relation::Collector, "Ads, statistics and reports of errors", "The app should work without these."),
    (Relation::Maker, "The maker of the app", "A company can collect data on its own hosts too."),
    (Relation::Other, "Other companies", "They are for signing in, payments, files and the like."),
    (Relation::Unknown, "Doorman doesn’t know these", "Nobody says whose they are, or what they are for."),
];

fn link(app: &AppPath, change: &[(&str, &str)]) -> String {
    let query = [("app", app.as_str())].into_iter().chain(change.iter().copied());
    format!("?privacy&{}", Serializer::new(String::new()).extend_pairs(query).finish())
}

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this does nothing.
    pub(super) fn change_contact(&self, query: &Query) -> Result<(), String> {
        let blocked = query.get::<App>("block-app").map(|app| (app, Action::Block));
        let change = blocked.or_else(|| Some((query.get("app")?, query.get("set")?)));
        let (Some((app, action)), Some(to)) = (change, query.get::<Destination>("to")) else { return Ok(()) };
        let profile = self.profiles.current().map_err(|error| error.to_string())?;
        self.set(&profile, &app, &to, Some(action))
    }

    pub(super) fn privacy_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let rules = self.rules(&self.profiles.current()?)?;
        let log = self.desktop.connections(DAYS);
        let is_off = log.is_none();
        let app = query.get::<AppPath>("app");
        let mut contacts = self.contacts(&log.unwrap_or_default(), &rules);
        contacts.retain(|contact| app.as_ref().is_none_or(|app| contact.app == *app));
        let today = self.desktop.now().day;
        let warnings = match self.settings().warnings {
            Warnings::Off => Vec::new(),
            _ => Dismissed::new(self.desktop.folder()).leave_out(Warning::all(&contacts, today)),
        };
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Privacy))
            main {
                @if let Some(app) = &app {
                    p.back { a.quiet href="?privacy" { "‹ All apps" } }
                    h1 { (app.name()) }
                } @else {
                    h1 { "Privacy" }
                }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if is_off {
                    (problem_note("Doorman is off, so nobody can read its log."))
                } @else if contacts.is_empty() {
                    p { "Doorman’s log says nothing about this in the last " (DAYS) " days." }
                } @else if app.is_some() {
                    (worth_a_look(&warnings))
                    (report(&contacts, today))
                } @else {
                    p { "Whom your apps have contacted in the last " (DAYS) " days. Doorman finds this out on your Mac, and asks nobody." }
                    (worth_a_look(&warnings))
                    (overview(&contacts))
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

/// Each with what someone can do about it. What is only an experiment comes last.
fn worth_a_look(warnings: &[Warning]) -> Html {
    let (unusual, others): (Vec<&Warning>, Vec<&Warning>) =
        warnings.iter().partition(|warning| warning.kind == WarningKind::Unusual);
    html! {
        @if !others.is_empty() {
            h2.section { "Worth a look" }
            ul.contacts { @for warning in others.iter().take(WARNINGS) { (line(warning)) } }
            @if others.len() > WARNINGS { p { "And " (others.len() - WARNINGS) " more, once you have dealt with these" } }
        }
        @if !unusual.is_empty() {
            h2.section { "Unusual" }
            p { "This is an experiment. Most of it is harmless." }
            ul.contacts { @for warning in unusual.iter().take(WARNINGS) { (line(warning)) } }
        }
    }
}

fn line(warning: &Warning) -> Html {
    let title = warning.title();
    html! {
        li {
            img src=(icon("app", warning.app.as_str())) alt="" width="28" height="28";
            span.app { strong { (title) } small { (warning.text) } }
            @match (warning.rule(), &warning.to) {
                (Some(Rule { app, destination, .. }), _) => {
                    @let query = [("block-app", app.to_string()), ("to", destination.to_string())];
                    a.button aria-label={ "Block " (title) } href={ "?privacy&" (Serializer::new(String::new()).extend_pairs(query).finish()) } { "Block" }
                }
                (None, Some(to)) if warning.kind != WarningKind::Unusual => {
                    a.button aria-label={ "Why was " (to) " blocked for " (warning.app.name()) "?" } href={ (why::link(&warning.app, to)) "&from=privacy" } { "Why?" }
                }
                _ => {}
            }
            a.quiet aria-label={ "Dismiss: " (title) } href={ "?privacy" (why::dismissal(warning)) } { "Dismiss" }
        }
    }
}

/// A line for every app, with the ones that most companies get data from first.
fn overview(contacts: &[Contact]) -> Html {
    let mut apps = BTreeMap::<&AppPath, Vec<&Contact>>::new();
    for contact in contacts {
        apps.entry(&contact.app).or_default().push(contact);
    }
    let mut apps: Vec<_> = apps.into_iter().map(|(app, contacts)| (app, collectors(&contacts), contacts)).collect();
    apps.sort_by_key(|(app, collectors, _)| (Reverse(*collectors), app.name().to_lowercase()));
    let (macos, others): (Vec<_>, Vec<_>) = apps.into_iter().partition(|(app, ..)| app.is_part_of_macos());
    html! {
        @for (title, apps) in [("Apps", others), ("Parts of macOS", macos)] {
            @if !apps.is_empty() {
                h2.section { (title) }
                ul.contacts { @for (app, collectors, contacts) in &apps { (app_line(app, *collectors, contacts)) } }
            }
        }
    }
}

fn app_line(app: &AppPath, collectors: usize, contacts: &[&Contact]) -> Html {
    let blocked = contacts.iter().filter(|contact| contact.is_blocked).count();
    html! {
        li {
            img src=(icon("app", app.as_str())) alt="" width="28" height="28" loading="lazy";
            span.app {
                a.name title=(app) href=(link(app, &[])) { (app.name()) }
                @if let Some(reason) = Signatures::of(contacts.iter().copied()).unverified() { small { (reason.label()) } }
            }
            span.amount {
                @match collectors {
                    0 => {}
                    1 => { "1 company for ads, statistics or errors" }
                    _ => { (collectors) " companies for ads, statistics or errors" }
                }
                small { (hosts(contacts.len())) @if blocked > 0 { ", " (blocked) " blocked" } }
            }
        }
    }
}

/// About one app.
fn report(contacts: &[Contact], today: Day) -> Html {
    let app = &contacts[0].app;
    let is_new = |contact: &Contact| today.number() - contact.first.day.number() < DAYS_OF_NEW;
    let has_old = !contacts.iter().all(is_new); // everything is new in the first days of an app, or of Doorman
    html! {
        dl.facts {
            dt { "App by" }
            dd { (contacts[0].maker()) }
            dt { "Contacted" }
            dd { (hosts(contacts.len())) " in the last " (DAYS) " days" }
        }
        @if is_browser(app) { p { "This is a browser, so most of it depends on the pages that you open." } }
        @for (relation, title, about) in SECTIONS {
            @let part = of_relation(contacts, relation);
            @let sent: u64 = part.iter().map(|contact| contact.sent).sum();
            @if !part.is_empty() {
                h2.section { (title) }
                p { (about) @if relation == Relation::Collector && sent > 0 { " They got " (size(sent)) " from it." } }
                ul.contacts {
                    @for contact in part.iter().take(CONTACTS) { (contact_line(contact, today, has_old && is_new(contact))) }
                }
                @if part.len() > CONTACTS { p { "And " (part.len() - CONTACTS) " more. You find them under Connections." } }
            }
        }
    }
}

fn contact_line(contact: &Contact, today: Day, is_new: bool) -> Html {
    let Contact { app, to, ownership, role, allowed, blocked, sent, received, first, block, .. } = contact;
    let set = |action: &str| link(app, &[("to", &to.to_string()), ("set", action)]);
    html! {
        li {
            span.app {
                strong { (contact.name()) }
                @if is_new { span.new { "new " (first.day.brief(today)) } }
                @if ownership.company().is_some() { small { (to) } }
                @match (role, ownership) {
                    (Some((role, Source::Name)), _) => { small { (role.purpose()) ", as its name suggests" } }
                    (Some((role, _)), _) => { small { (role.purpose()) } }
                    (None, Ownership::Rented(_) | Ownership::Probably) => { small { (ownership) } }
                    _ => {}
                }
            }
            span.amount {
                @if *blocked > 0 { "blocked " (why::times(*blocked)) }
                @if *allowed > 0 { small { (why::times(*allowed)) ", ↓ " (size(*received)) " ↑ " (size(*sent)) } }
            }
            @if contact.is_blocked {
                @if block.is_some() {
                    a.button aria-label={ "Why was " (to) " blocked?" } href={ (why::link(app, to)) "&from=privacy" } { "Why?" }
                } @else {
                    a.button aria-label={ "Allow " (to) } href=(set("allow")) { "Allow" }
                }
            } @else if contact.relation() == Relation::Collector {
                a.button aria-label={ "Block " (to) } href=(set("block")) { "Block" }
            }
        }
    }
}

/// The hosts of a company stay together, with the one that the app uses the most first.
fn of_relation(contacts: &[Contact], relation: Relation) -> Vec<&Contact> {
    let mut part: Vec<&Contact> = contacts.iter().filter(|contact| contact.relation() == relation).collect();
    part.sort_by_key(|contact| (contact.name().to_lowercase(), Reverse(contact.allowed + contact.blocked)));
    part
}

/// How many companies collect data from an app.
fn collectors(contacts: &[&Contact]) -> usize {
    let collectors = contacts.iter().filter(|contact| contact.relation() == Relation::Collector);
    collectors.map(|contact| contact.name()).collect::<BTreeSet<String>>().len()
}

fn hosts(number: usize) -> String {
    if number == 1 { "1 host".to_string() } else { format!("{number} hosts") }
}
