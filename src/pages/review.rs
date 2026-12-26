//! A site of which an app reaches only some addresses. People see which these are before they change the whole site.

use maud::{Html, html};

use super::overview::named;
use super::simple::Simple;
use super::{Query, brief, example, page_address, state};
use crate::question::list_of;
use crate::{Action, App, Destination, Host, Rule, Rules, Site};

/// What someone looks at in the simple window.
pub(super) struct Review {
    app: App,
    site: Site,
    /// The address that someone has changed last. It stays, also if no rule names it any more.
    last: Option<Destination>,
}

impl Review {
    pub(super) fn of(query: &Query) -> Option<Self> {
        let host = query.text("review")?.parse().ok()?;
        Some(Self { app: query.get("app")?, site: Site::of(&host), last: query.get("to") })
    }

    /// Leads to it.
    pub(super) fn address(app: &App, site: &Site) -> String {
        page_address([("review", site.home.as_str()), ("app", &app.to_string())])
    }
}

/// An address of a site, and what Doorman does with it.
pub(super) struct Address {
    pub(super) to: Destination,
    pub(super) state: Option<Action>,
    /// Whether a rule for this app names it.
    has_rule: bool,
}

/// The rules for an app about single addresses of a site. Whoever changes the whole site gives them up.
pub(super) fn exceptions<'a>(rules: &'a Rules, app: &App, site: &Site) -> impl Iterator<Item = &'a Rule> {
    rules.iter().filter(move |rule| {
        let is_single = !matches!(rule.destination.host, Host::Site(_));
        is_single && rule.app == *app && is_about(rule, app, site)
    })
}

/// Whether a rule for an app is about a site, or about a part of it.
pub(super) fn is_about(rule: &Rule, app: &App, site: &Site) -> bool {
    let host = example(app, &rule.destination).and_then(|connection| connection.host);
    host.is_some_and(|host| Site::of(&host) == *site)
}

impl Simple<'_> {
    /// Those that the app has reached or wanted to, and those that only a rule names.
    pub(super) fn addresses(&self, app: &App, site: &Site, known: &[Destination]) -> Vec<Address> {
        let (rules, listed) = (self.overview.rules, self.overview.listed);
        let ruled: Vec<&Destination> = exceptions(rules, app, site).map(|rule| &rule.destination).collect();
        let is_known = |to: &Destination| known.iter().any(|place| place.host == to.host);
        let others = ruled.iter().copied().filter(|to| !is_known(to));
        let address = |to: &Destination| Address {
            state: state(rules, listed, app, to),
            has_rule: ruled.iter().any(|ruled| ruled.host == to.host),
            to: to.clone(),
        };
        known.iter().chain(others).map(address).collect()
    }

    pub(super) fn review_dialog(&self) -> Html {
        let Some(Review { app, site, last }) = &self.review else { return html! {} };
        let entries = self.overview.apps.iter().filter(|entry| App::At(entry.app.clone()) == *app);
        let Some(entry) = entries.flat_map(|entry| &entry.sites).find(|entry| entry.site == *site) else {
            return html! {};
        };
        let mut known = entry.destinations();
        known.extend(last.iter().filter(|last| !known.contains(last)).cloned().collect::<Vec<_>>());
        let addresses = self.addresses(app, site, &known);
        let of_site = [("app", app.to_string()), ("site", site.home.to_string())];
        let all =
            |set: &str| page_address(of_site.iter().map(|(key, value)| (*key, value.as_str())).chain([("set", set)]));
        let ruled = addresses.iter().filter(|address| address.has_rule).map(|address| address.to.host.label());
        let ruled: Vec<String> = ruled.collect();
        html! {
            div.dialog role="dialog" aria-modal="true" aria-labelledby="review" {
                div {
                    h2 id="review" { (site.name) " in " (app.name()) }
                    p { (summary(&addresses)) }
                    ul { @for address in &addresses { (self.address_row(app, site, address)) } }
                    @if !ruled.is_empty() { p { "“Allow all” and “Block all” replace your rules for " (list_of(&ruled)) "." } }
                    div.buttons {
                        a.button href=(all("allow")) { "Allow all…" }
                        a.button href=(all("block")) { "Block all…" }
                        a.button.cancel href="?" autofocus { "Done" }
                    }
                }
            }
        }
    }

    fn address_row(&self, app: &App, site: &Site, Address { to, state, .. }: &Address) -> Html {
        let (rules, listed, now) = (self.overview.rules, self.overview.listed, self.overview.now);
        let connection = example(app, to);
        let rule = connection.as_ref().and_then(|connection| rules.deciding_rule(connection));
        let until = rule.filter(|_| *state == Some(Action::Block)).and_then(|rule| rule.until);
        let is_listed =
            *state == Some(Action::Block) && connection.is_some_and(|connection| listed.contains_key(&connection));
        let (host, label) = (to.host.label(), app.to_string());
        let place = [("review", site.home.as_str()), ("app", label.as_str()), ("to", &to.to_string())];
        html! {
            li {
                @let answer = self.overview.answer_about(app, to, &format!("{host} in {}", app.name()));
                (named(&host, html! {
                    @if let Some(answer) = answer { (answer) }
                    @else if let Some(end) = until { small { "blocked until " (brief(end, now)) } }
                    @else if is_listed { small { "on a blocklist" } }
                }))
                (super::decision(*state, &format!("{} to {host}", app.name()), &place))
            }
        }
    }
}

/// Such as `1 of 3 addresses blocked`. If none is, Doorman asks about the others.
pub(super) fn summary(addresses: &[Address]) -> String {
    let count = |action: Action| addresses.iter().filter(|address| address.state == Some(action)).count();
    let (number, done) = match count(Action::Block) {
        0 => (count(Action::Allow), "allowed"),
        blocked => (blocked, "blocked"),
    };
    format!("{number} of {} addresses {done}", addresses.len())
}
