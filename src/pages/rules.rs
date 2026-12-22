//! The page with all rules of a profile, and how often they were used.

use std::io;

use maud::{Html, html};

use super::{Desktop, EVERYTHING, Page, Pages, brief, navigation, problem_note};
use crate::{App, Connection, Moment, ProfileName, Rule};

const DAYS_OF_LOG: u16 = 30;

impl<D: Desktop> Pages<D> {
    pub(super) fn rules_page(&self, profile: &ProfileName, problem: Option<String>) -> io::Result<Html> {
        let rules = self.rules(profile)?;
        let profiles = self.profiles.list()?;
        let shown = profiles.iter().find(|other| other.name == *profile);
        let shown = shown.ok_or_else(|| io::Error::other(format!("There is no profile {profile}.")))?;
        let mut uses: Vec<(&Rule, u64, Option<Moment>)> = rules.iter().map(|rule| (rule, 0, None)).collect();
        for logged in self.desktop.connections(DAYS_OF_LOG).unwrap_or_default() {
            let connection = Connection { app: logged.program, host: logged.host, address: logged.address };
            let Some(rule) = rules.deciding_rule(&connection) else { continue };
            if let Some((_, count, last)) = uses.iter_mut().find(|(other, ..)| std::ptr::eq(*other, rule)) {
                *count += 1;
                *last = (*last).max(Some(logged.start));
            }
        }
        uses.sort_by_key(|(_, count, _)| *count);
        let now = self.desktop.now();
        Ok(html! {
            (navigation(&profiles, &Page::Rules(profile.clone())))
            main {
                h1 { "Rules of " (profile) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p { "How many connections of the last " (DAYS_OF_LOG) " days each rule covers. One that covers none may no longer be needed." }
                table.rules {
                    tr { th { "App" } th { "Where to" } th { "What" } th.number { "Times" } th.number { "Last" } th {} }
                    @for (rule, count, last) in &uses {
                        tr {
                            td { strong { (rule.app.name()) } @if let App::At(path) = &rule.app { small { (path) } } }
                            td { @if rule.destination == EVERYTHING { "every address" } @else { (rule.destination) } }
                            td { (rule.action) @if let Some(until) = rule.until { small { "until " (brief(until, now)) } } }
                            td.number { @if *count == 0 { "never" } @else { (count) } }
                            td.number { @if let Some(last) = last { (last.day) } }
                            td.number {
                                a.quiet aria-label={ "Remove " (rule) }
                                    href=(shown.link(&[("rules", ""), ("unrule", &rule.to_string())])) { "Remove" }
                            }
                        }
                    }
                }
                p { a.quiet href=(shown.link(&[])) { "Back to " (profile) } }
            }
        })
    }
}
