//! The page that explains why Doorman has blocked an app's connections to a host, and lets someone change that.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::overview::icon;
use super::{Desktop, Page, Pages, Query, brief, mode_switch, navigation, problem_note, state};
use crate::{
    Action, Advice, App, AppPath, Connection, Contact, Days, Destination, End, Explanation, Mode, Moment, Rule, Rules,
    Source, Tallies, Warning,
};

pub(super) const DAYS: u32 = 30;

/// What to add to the address of a page, so that a warning doesn't come again.
pub(super) fn dismissal(warning: &Warning) -> String {
    format!("&{}", Serializer::new(String::new()).append_pair("dismiss", &warning.key()).finish())
}

/// Leads to the page.
pub(super) fn link(app: &AppPath, to: &Destination) -> String {
    let query = [("app", app.to_string()), ("to", to.to_string())];
    format!("?why&{}", Serializer::new(String::new()).extend_pairs(query).finish())
}

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this does nothing.
    pub(super) fn change_why(&self, query: &Query) -> Result<(), String> {
        let (Some(app), Some(to)) = (query.get::<App>("app"), query.get::<Destination>("to")) else { return Ok(()) };
        let profile = self.profiles.current().map_err(|error| error.to_string())?;
        if query.has("ask") {
            let rules = self.rules(&profile).map_err(|error| error.to_string())?;
            let question = self.blocked(query, &rules).map(|(contact, block)| question(&contact, &block));
            self.desktop.copy(&question.unwrap_or_default());
        }
        let until = match query.text("allow") {
            Some("hour") => Some(End::At(self.desktop.now().in_an_hour())),
            Some(_) => None,
            None if query.has("block") => return self.set(&profile, &app, &to, Some(Action::Block)),
            None => return Ok(()),
        };
        self.change_rules(&profile, Rule { action: Action::Allow, app, destination: to, until }.words())
    }

    /// What was blocked, if that is in the log.
    fn blocked(&self, query: &Query, rules: &Rules) -> Option<(Contact, Explanation)> {
        let contact = self.contacts(&self.tallies()?.only(query.get("app")?, query.get("to")?), rules).pop()?;
        let explanation = contact.block.clone()?;
        Some((contact, explanation))
    }

    /// Whom the apps have contacted. None if the firewall is off.
    pub(super) fn tallies(&self) -> Option<Tallies> {
        let tallies = self.past_and_today(&self.tallies, Days::Last(DAYS), (), |log| Tallies::of(log));
        tallies.map(|[past, today]| past.with(today))
    }

    pub(super) fn contacts(&self, tallies: &Tallies, rules: &Rules) -> Vec<Contact> {
        tallies
            .contacts(rules, |connections: &[Connection]| rules.block(connections, &self.desktop.listed(connections)))
    }

    pub(super) fn why_page(&self, query: &Query, mode: Mode, problem: Option<String>) -> io::Result<Html> {
        let (is_simple, now) = (mode == Mode::Simple, self.desktop.now());
        let (page, back) = match query.text("from") {
            _ if is_simple => (Page::Connections, "?"),
            Some("privacy") => (Page::Privacy, "?privacy"),
            _ => (Page::Connections, "?connections&days=30&only=blocked"),
        };
        let from = query.text("from").map(|from| format!("&from={from}")).unwrap_or_default();
        let rules = self.rules(&self.profiles.current()?)?;
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &page)) }
            main.simple[is_simple] {
                h1 { "Why was this blocked?" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if query.has("ask") { p.note role="status" { "Copied. Paste it into a chat with an AI." } }
                @if let Some((contact, explanation)) = self.blocked(query, &rules) {
                    @let Contact { app: path, to, .. } = &contact;
                    @let app = App::At(path.clone());
                    @let link = |key, value| format!("{}&{key}={value}{from}", link(path, to));
                    (heading(path, &explanation))
                    (facts(&contact, &explanation, now))
                    @if state(&rules, &self.listed([(&app, to)]), &app, to) == Some(Action::Allow) {
                        @let until = rules.find(&app, to).and_then(|rule| rule.until);
                        p.note role="status" {
                            "Doorman allows this " (until.map_or("now".to_string(), |end| format!("until {}", brief(end, now)))) ". "
                            "If " (path.name()) " doesn’t notice, open it again."
                        }
                        div.buttons {
                            a.button href=(link("block", "")) { "Block it again" }
                            a.button href=(back) { "Done" }
                        }
                    } @else {
                        div.buttons {
                            // Then it isn't worth a look any more.
                            @let warning = Warning::about(&contact).filter(|_| !is_simple);
                            a.button href={ (back) (warning.map(|warning| dismissal(&warning)).unwrap_or_default()) } { "Leave it blocked" }
                            @if explanation.advice != Advice::Keep {
                                a.button href=(link("allow", "hour")) { "Allow for an hour" }
                                a.button href=(link("allow", "always")) { "Allow always" }
                            }
                        }
                    }
                    p { "Not sure? " a.quiet href=(link("ask", "")) { "Copy a question for an AI" } }
                } @else {
                    p { "Doorman’s log says nothing about this in the last " (DAYS) " days." }
                    div.buttons { a.button href=(back) { "Back" } }
                }
                (mode_switch(mode, false))
            }
        })
    }
}

fn heading(app: &AppPath, explanation: &Explanation) -> Html {
    let level = match explanation.advice {
        Advice::Keep => "keep",
        Advice::Review => "review",
        Advice::Fine => "fine",
        Advice::OwnChoice | Advice::Unclear => "unclear",
    };
    html! {
        p.ways {
            img src=(icon("app", app.as_str())) alt="" width="32" height="32";
            strong { (app.name()) } " → " strong { (explanation.blocked.place().label()) }
        }
        p class={ "advice " (level) } { strong { (explanation.headline()) } " " (explanation.reason()) }
    }
}

fn facts(contact: &Contact, explanation: &Explanation, now: Moment) -> Html {
    let Explanation { blocked, ownership, role, cause, .. } = explanation;
    html! {
        dl.facts {
            dt { "App by" }
            dd {
                (explanation.maker())
                @if let Some(moment) = contact.signatures.answered() { small { "macOS confirmed that " (moment.with_date(now)) "." } }
                @if let Some((moment, failure)) = contact.signatures.newer_failure() {
                    small { (failure.label()) ", " (moment.with_date(now)) "." }
                }
            }
            @if blocked.is_call { dt { "What for" } dd { "A call, a game or something else over UDP" } }
            @else { dt { "Host of" } dd { (ownership) } }
            @if let Some((role, source)) = role {
                dt { "What for" }
                dd {
                    (role.purpose())
                    @if let Source::Company(company, page) = source {
                        @let query = Serializer::new(String::new()).append_pair("page", page).finish();
                        small { a.quiet title=(page) href={ "web?" (query) } { (company) " says so ↗" } }
                    } @else {
                        small { (source) }
                    }
                }
            }
            dt { "Blocked by" }
            dd { (cause) }
            @if let Some(loss) = explanation.loss() { dt { "Without it" } dd { (loss) } }
            dt { "Tried" }
            dd { (times(contact.blocked)) " in the last " (DAYS) " days. Latest: " (blocked.start.brief(now)) }
        }
    }
}

pub(super) fn times(number: usize) -> String {
    if number == 1 { "once".to_string() } else { format!("{number} times") }
}

/// For an AI in a chat.
fn question(Contact { app: path, to, blocked: number, .. }: &Contact, explanation: &Explanation) -> String {
    let Explanation { blocked, cause, .. } = explanation;
    let signature = match &blocked.signer {
        Some(signer) if signer.is_verified() => format!("signed by {signer}"),
        Some(signer) => signer.label(),
        None => "with an unknown signature".to_string(),
    };
    format!(
        "Doorman, the firewall on my Mac, has blocked {app} ({program}, {signature}) from connecting to {to} \
         ({address}). What has blocked it: {cause}. The app has tried it {times} in the last {DAYS} days.\n\n\
         Who owns this host, what is it for, and does the app need it? Say clearly what is proven, with a link to a \
         page of that company, and what is a guess. A blocked attempt has delivered no data. If you search the web, \
         search only for the names of the host, the app and the companies.\n\n\
         Then tell me in one plain sentence whether to keep it blocked, or to allow it for this app with this command: \
         doorman allow {path} {to}",
        app = path.name(),
        program = blocked.program,
        address = blocked.address.ip(),
        times = times(*number),
        path = shell_words::quote(path.as_str()),
    )
}
