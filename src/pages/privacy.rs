//! The reports about whom each app has contacted, and what is worth a look in them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::why::{self, DAYS};
use super::{Desktop, Listed, Page, Pages, Query, mode_switch, navigation, problem_note, state};
use crate::{
    Action, Advice, App, AppPath, Contact, Day, Destination, Mode, Ownership, Relation, Rules, Signer, Source,
    is_browser, size,
};

/// So many of them fit on a page that someone still reads.
const FINDINGS: usize = 12;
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

/// What applies right now.
struct Now {
    rules: Rules,
    listed: Listed,
    today: Day,
}

fn link(app: &AppPath, change: &[(&str, &str)]) -> String {
    let query = [("app", app.as_str())].into_iter().chain(change.iter().copied());
    format!("?privacy&{}", Serializer::new(String::new()).extend_pairs(query).finish())
}

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this does nothing.
    pub(super) fn change_contact(&self, query: &Query) -> Result<(), String> {
        let (Some(app), Some(to), Some(action)) =
            (query.get::<App>("app"), query.get::<Destination>("to"), query.get::<Action>("set"))
        else {
            return Ok(());
        };
        let profile = self.profiles.current().map_err(|error| error.to_string())?;
        self.set(&profile, &app, &to, Some(action))
    }

    pub(super) fn privacy_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let rules = self.rules(&self.profiles.current()?)?;
        let log = self.desktop.connections(DAYS);
        let is_off = log.is_none();
        let app = query.get::<AppPath>("app");
        let mut contacts = Contact::all(&log.unwrap_or_default(), &rules);
        contacts.retain(|contact| app.as_ref().is_none_or(|app| contact.app == *app));
        let apps: Vec<App> = contacts.iter().map(|contact| App::At(contact.app.clone())).collect();
        let listed = self.listed(apps.iter().zip(contacts.iter().map(|contact| &contact.to)));
        let now = Now { rules, listed, today: self.desktop.now().day };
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
                    (now.report(&contacts))
                } @else {
                    (now.overview(&contacts))
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

impl Now {
    fn is_blocked(&self, Contact { app, to, .. }: &Contact) -> bool {
        state(&self.rules, &self.listed, &App::At(app.clone()), to) == Some(Action::Block)
    }

    /// Whether someone should look at it: a block that may be a mistake, or an app that wants to reach criminals. In a
    /// browser, a page can lead there.
    fn is_worth_a_look(&self, contact: &Contact) -> bool {
        let is_worth = match contact.block.as_ref().map(|block| block.advice) {
            Some(Advice::Review) => true,
            Some(Advice::Keep) => !is_browser(&contact.app),
            _ => false,
        };
        is_worth && self.is_blocked(contact)
    }

    /// A line for every app, and before that what is worth a look.
    fn overview(&self, contacts: &[Contact]) -> Html {
        let mut findings: Vec<&Contact> = contacts.iter().filter(|contact| self.is_worth_a_look(contact)).collect();
        findings.sort_by_key(|contact| Reverse(contact.blocked));
        let mut apps = BTreeMap::<&AppPath, Vec<&Contact>>::new();
        for contact in contacts {
            apps.entry(&contact.app).or_default().push(contact);
        }
        let mut apps: Vec<_> = apps.into_iter().map(|(app, contacts)| (app, collectors(&contacts), contacts)).collect();
        apps.sort_by_key(|(app, collectors, _)| (Reverse(*collectors), app.name().to_lowercase()));
        let (macos, others): (Vec<_>, Vec<_>) = apps.into_iter().partition(|(app, ..)| app.is_part_of_macos());
        html! {
            p { "Whom your apps have contacted in the last " (DAYS) " days. Doorman finds this out on your Mac, and asks nobody." }
            @if !findings.is_empty() {
                h2.section { "Worth a look" }
                ul.contacts {
                    @for contact in findings.iter().take(FINDINGS) {
                        li {
                            img src=(icon("app", contact.app.as_str())) alt="" width="28" height="28";
                            span.app {
                                strong { (contact.app.name()) " → " (contact.to) }
                                @if let Some(block) = &contact.block { small { (block.headline()) " " (block.reason()) } }
                            }
                            (why_link(contact, &format!("Why was {} blocked for {}?", contact.to, contact.app.name())))
                        }
                    }
                }
                @if findings.len() > FINDINGS { p { "And " (findings.len() - FINDINGS) " more" } }
            }
            @for (title, apps) in [("Apps", others), ("Parts of macOS", macos)] {
                @if !apps.is_empty() {
                    h2.section { (title) }
                    ul.contacts { @for (app, collectors, contacts) in &apps { (self.app(app, *collectors, contacts)) } }
                }
            }
        }
    }

    /// Its line among all apps.
    fn app(&self, app: &AppPath, collectors: usize, contacts: &[&Contact]) -> Html {
        let blocked = contacts.iter().filter(|contact| self.is_blocked(contact)).count();
        html! {
            li {
                img src=(icon("app", app.as_str())) alt="" width="28" height="28" loading="lazy";
                span.app {
                    a.name title=(app) href=(link(app, &[])) { (app.name()) }
                    @if contacts.iter().any(|contact| contact.signer == Some(Signer::Nobody)) { small { "Nobody has signed it" } }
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
    fn report(&self, contacts: &[Contact]) -> Html {
        let app = &contacts[0].app;
        let is_new = |contact: &Contact| self.today.number() - contact.first.day.number() < DAYS_OF_NEW;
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
                        @for contact in part.iter().take(CONTACTS) { (self.row(contact, has_old && is_new(contact))) }
                    }
                    @if part.len() > CONTACTS { p { "And " (part.len() - CONTACTS) " more. You find them under Connections." } }
                }
            }
        }
    }

    fn row(&self, contact: &Contact, is_new: bool) -> Html {
        let Contact { app, to, ownership, role, allowed, blocked, sent, received, first, block, .. } = contact;
        let set = |action: &str| link(app, &[("to", &to.to_string()), ("set", action)]);
        html! {
            li {
                span.app {
                    strong { (contact.name()) }
                    @if is_new { span.new { "new " (first.day.brief(self.today)) } }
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
                @if self.is_blocked(contact) {
                    @if block.is_some() {
                        (why_link(contact, &format!("Why was {to} blocked?")))
                    } @else {
                        a.button aria-label={ "Allow " (to) } href=(set("allow")) { "Allow" }
                    }
                } @else if contact.relation() == Relation::Collector {
                    a.button aria-label={ "Block " (to) } href=(set("block")) { "Block" }
                }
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

fn why_link(contact: &Contact, label: &str) -> Html {
    html! { a.button aria-label=(label) href=(why::link(&contact.app, &contact.to)) { "Why?" } }
}

fn hosts(number: usize) -> String {
    if number == 1 { "1 host".to_string() } else { format!("{number} hosts") }
}
