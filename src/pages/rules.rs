//! The page with all rules of a profile, and how often they were used.

use std::io;

use maud::{Html, html};

use super::{Desktop, EVERYTHING, Page, Pages, brief, mode_switch, navigation, problem_note};
use crate::{App, Days, Mode, ProfileName, RuleUses};

const DAYS_OF_LOG: u32 = 30;

impl<D: Desktop> Pages<D> {
    pub(super) fn rules_page(&self, profile: &ProfileName, problem: Option<String>) -> io::Result<Html> {
        let rules = self.rules(profile)?;
        let profiles = self.profiles.list()?;
        let shown = profiles.iter().find(|other| other.name == *profile);
        let shown = shown.ok_or_else(|| io::Error::other(format!("There is no profile {profile}.")))?;
        let uses = self
            .past_and_today(&self.rule_uses, Days::Last(DAYS_OF_LOG), rules.clone(), |log| RuleUses::of(&rules, log));
        let uses = uses.map(|[past, today]| past.with(today)).unwrap_or_default();
        let now = self.desktop.now();
        Ok(html! {
            (navigation(&profiles, &Page::Rules(profile.clone())))
            main {
                h1 { "Rules of " (profile) }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p { "This shows how often each rule was used in the last " (DAYS_OF_LOG) " days. You may not need the others any more." }
                table.rules {
                    thead {
                        tr { th { "App" } th { "Where to" } th { "What" } th.number { "Times" } th.number { "Last" } th {} }
                    }
                    tbody data-list="sorted" {
                        @for (rule, count, last) in uses.list(&rules) {
                            tr data-key=(rule) {
                                td { strong { (rule.app.name()) } @if let App::At(path) = &rule.app { small { (path) } } }
                                td { @if rule.destination == EVERYTHING { "every address" } @else { (rule.destination) } }
                                td { (rule.action) @if let Some(until) = rule.until { small { "until " (brief(until, now)) } } }
                                td.number { @if count == 0 { "never" } @else { (count) } }
                                td.number { @if let Some(last) = last { (last.day.short()) } }
                                td.number {
                                    a.quiet aria-label={ "Remove " (rule) }
                                        href=(shown.link(&[("rules", ""), ("unrule", &rule.to_string())])) { "Remove" }
                                }
                            }
                        }
                    }
                }
                p { a.quiet href=(shown.link(&[])) { "Back to " (profile) } }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}
