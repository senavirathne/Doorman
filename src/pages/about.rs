//! The page about Doorman itself, in both modes.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, mode_switch, navigation};
use crate::about::LICENSE;
use crate::{About, GUIDE, ISSUES, Mode, RELEASES, VERSION};

impl<D: Desktop> Pages<D> {
    pub(super) fn about_page(&self, query: &Query, mode: Mode) -> io::Result<Html> {
        let (about, is_simple) = (About::load(self.profiles.file_in_use()), mode == Mode::Simple);
        if query.has("copy") {
            self.desktop.copy(&about.to_string());
        }
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &Page::About)) }
            main.simple[is_simple] {
                h1 { "About Doorman" }
                @if query.has("copy") { p.note role="status" { "Copied. You can paste it into a report." } }
                dl.facts {
                    dt { "Version" }
                    dd { (VERSION) }
                    @for (name, text) in about.facts() { dt { (name) } dd { (text) } }
                }
                div.buttons {
                    a.button href=(web(GUIDE)) { "Guide ↗" }
                    a.button href=(web(RELEASES)) { "What’s new ↗" }
                    a.button href=(web(ISSUES)) { "Report a problem ↗" }
                    a.button href="?about&copy" { "Copy for a report" }
                    @if is_simple { a.button href="?" { "Done" } }
                }
                h2.section { "License" }
                p { "Doorman is free. You may use it, change it and pass it on, as long as this text stays with it:" }
                pre.license { (LICENSE) }
                p { "It contains software of others, with licenses of their own. " a.quiet href="web?licenses" { "Other licenses…" } }
                (mode_switch(mode, false))
            }
        })
    }
}

/// Leads to a page on the web, in the browser.
fn web(page: &str) -> String {
    format!("web?{}", Serializer::new(String::new()).append_pair("page", page).finish())
}
