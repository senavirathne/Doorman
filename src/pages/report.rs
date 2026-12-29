//! The page where people prepare a report of a problem, in both modes. They see all of it, and send it themselves.

use std::collections::BTreeSet;
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, app_options, mode_switch, navigation, problem_note};
use crate::{App, AppPath, Mode};

impl<D: Desktop> Pages<D> {
    pub(super) fn report_page(&self, query: &Query, mode: Mode) -> io::Result<Html> {
        let is_simple = mode == Mode::Simple;
        let what = query.text("report").unwrap_or_default().trim().replace("\r\n", "\n");
        let app = query.text("app").filter(|app| !app.is_empty());
        let words = [vec!["report", what.as_str()], app.map_or(Vec::new(), |app| vec!["for", app])].concat();
        let command = |end: &[&str]| self.desktop.output(&[&words, end].concat());
        let report = (!what.is_empty()).then(|| command(&[]));
        let opened = query.text("to").map(|way| command(&["to", way]));
        let is_copied = query.has("copy");
        if let (true, Some(Ok(text))) = (is_copied, &report) {
            self.desktop.copy(text);
        }
        let address = |key: &str, value: &str| {
            let pairs = [("report", what.as_str()), ("app", app.unwrap_or_default()), (key, value)];
            format!("?{}", Serializer::new(String::new()).extend_pairs(pairs).finish())
        };
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &Page::Report)) }
            main.simple[is_simple] {
                h1 { "Report a problem" }
                p { "Say what went wrong. You see the whole report first, and nothing is sent until you do that yourself." }
                form.report {
                    label for="report" { "What went wrong?" }
                    textarea id="report" name="report" aria-label="What went wrong?" rows="4" required autofocus[what.is_empty()]
                        placeholder="What did you do, and what happened then?" { (what) }
                    p {
                        label for="app" { "Add the latest connections of" }
                        " " select id="app" name="app" { option value="" { "No app" } (self.apps_to_report(app)) }
                        small { "They show which sites the app has contacted." }
                    }
                    button.button { "Show the report" }
                }
                @match &report {
                    None => {}
                    Some(Err(problem)) => { (problem_note(problem)) }
                    Some(Ok(text)) => {
                        h2.section { "The report" }
                        pre.report { (text) }
                        @match &opened {
                            Some(Ok(text)) => { p.note role="status" { (text) } }
                            Some(Err(problem)) => { (problem_note(problem)) }
                            None if is_copied => { p.note role="status" { "Copied." } }
                            None => {}
                        }
                        h2.section { "Send it" }
                        p { strong { "On GitHub," } " you need an account. Everyone can read the report, and you can follow the answer." }
                        p { strong { "By mail," } " you need no account, and only the people behind Doorman read it." }
                        div.buttons {
                            a.button href=(address("to", "github")) { "On GitHub ↗" }
                            a.button href=(address("to", "mail")) { "By mail ↗" }
                            a.button href=(address("copy", "")) { "Copy" }
                        }
                    }
                }
                @if is_simple { div.buttons { a.button href="?" { "Done" } } }
                (mode_switch(mode, false))
            }
        })
    }

    /// Those that people know, and that have used the network or wanted to.
    fn apps_to_report(&self, chosen: Option<&str>) -> Html {
        let activity = self.desktop.activity().unwrap_or_default();
        let data = activity.data.iter().map(|data| data.app.bundle());
        let recent = activity.recent.iter().filter_map(|recent| match &recent.rule.app {
            App::At(app) => Some(app.bundle()),
            _ => None,
        });
        let known = data.chain(recent).filter(|app| !app.is_part_of_system());
        let mut apps: Vec<App> = known.collect::<BTreeSet<AppPath>>().into_iter().map(App::At).collect();
        apps.sort_by_key(|app| app.name().to_lowercase());
        let chosen = chosen.and_then(|app| app.parse::<App>().ok());
        app_options(&apps.iter().collect::<Vec<_>>(), chosen.as_ref())
    }
}
