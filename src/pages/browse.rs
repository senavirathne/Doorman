//! The connections as icons or in columns, as Finder shows files. Both lead from an app to its sites and their hosts.

use std::collections::BTreeSet;
use std::net::IpAddr;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::connections::Found;
use super::table::{list, speeds, time_open};
use super::why;
use crate::blocklists::title;
use crate::{Action, Group, GroupBy, Site, Summary, group, short_names, size};

/// More would make the page slow. The search finds the others.
const ENTRIES: usize = 300;

/// The entries below what someone has opened, such as the sites of an app.
struct Level {
    kind: GroupBy,
    entries: Vec<Group>,
    /// The entry that is open too.
    opened: Option<usize>,
}

impl Level {
    fn opened(&self) -> Option<&Group> {
        self.opened.map(|index| &self.entries[index])
    }
}

impl Found<'_> {
    /// From the top down: what someone groups by, and then the app, the site and the host.
    fn kinds(&self) -> Vec<GroupBy> {
        let first = self.selection.group;
        let others = [GroupBy::App, GroupBy::Site, GroupBy::Host].into_iter().filter(|kind| Some(*kind) != first);
        first.into_iter().chain(others).collect()
    }

    /// Down to the first level in which nothing is open.
    fn levels(&self) -> Vec<Level> {
        let mut levels: Vec<Level> = Vec::new();
        for (depth, kind) in self.kinds().into_iter().enumerate() {
            let above = levels.last().map_or(Some(self.lines), |level| Some(&level.opened()?.lines));
            let Some(lines) = above else { break };
            let entries = self.entries(lines, kind);
            let name = self.selection.path.get(depth);
            let opened = entries.iter().position(|entry| Some(&entry.name) == name);
            levels.push(Level { kind, entries, opened });
        }
        levels
    }

    fn entries(&self, lines: &[Summary], kind: GroupBy) -> Vec<Group> {
        group(lines.to_vec(), kind, self.countries, &self.selection.filter)
    }

    pub(super) fn columns(&self) -> Html {
        let levels = self.levels();
        let path = &self.selection.path;
        html! {
            div.columns-view data-list="" {
                @for (depth, level) in levels.iter().enumerate() {
                    ul.column data-list="sorted" data-key=(path[..depth].join("\n")) {
                        @for entry in level.entries.iter().take(ENTRIES) {
                            (self.entry(entry, level.kind, &path[..depth], 18, path.get(depth) == Some(&entry.name)))
                        }
                    }
                }
                @if let Some(host) = levels.last().and_then(Level::opened) {
                    section.details data-key=(path.join("\n")) { (self.details(host)) }
                }
            }
        }
    }

    pub(super) fn icons(&self) -> Html {
        let mut levels = self.levels();
        let Some(level) = levels.pop() else { return html! {} };
        let path = &self.selection.path[..levels.len()];
        html! {
            @if !self.selection.path.is_empty() { (self.path()) }
            @if let Some(host) = level.opened() {
                section.details { (self.details(host)) }
            } @else if has_icon(level.kind) {
                (self.grid(&level.entries, level.kind, path))
            } @else {
                // The others are headings, with what they have below them.
                @for entry in &level.entries {
                    @let kind = self.kinds()[levels.len() + 1];
                    h2.section { (entry.name) }
                    (self.grid(&self.entries(&entry.lines, kind), kind, &below(path, &entry.name)))
                }
            }
        }
    }

    fn grid(&self, entries: &[Group], kind: GroupBy, path: &[String]) -> Html {
        html! {
            ul.icons-view data-list="sorted" {
                @for entry in entries.iter().take(ENTRIES) { (self.entry(entry, kind, path, 48, false)) }
            }
        }
    }

    /// Opens what is below it. The path is that of the entry above.
    fn entry(&self, entry: &Group, kind: GroupBy, path: &[String], size_of_icon: u32, is_open: bool) -> Html {
        let address = self.selection.open(below(path, &entry.name));
        html! {
            li data-key=(entry.name) {
                a aria-label=(entry.name) title=(entry.name) aria-current=[is_open.then_some("true")] href=(address) {
                    (icon(entry, kind, size_of_icon))
                    span { (entry.name) }
                    small { @if entry.open_times.seconds().is_none() { "blocked" } @else { (size(entry.sent + entry.received)) } }
                }
            }
        }
    }

    /// Leads back to each level above.
    fn path(&self) -> Html {
        let path = &self.selection.path;
        html! {
            div.path role="navigation" aria-label="Path" {
                a.quiet href=(self.selection.open(Vec::new())) { "All" }
                @for (depth, name) in path.iter().enumerate() {
                    " › "
                    @if depth + 1 == path.len() { strong { (name) } }
                    @else { a.quiet href=(self.selection.open(path[..=depth].to_vec())) { (name) } }
                }
            }
        }
    }

    /// Everything about the connections to a host.
    fn details(&self, host: &Group) -> Html {
        let Some(line) = host.lines.first() else { return html! {} };
        let latest = &line.latest;
        let addresses: BTreeSet<&IpAddr> = host.lines.iter().flat_map(|line| &line.addresses).collect();
        let others: Vec<&IpAddr> = addresses.into_iter().filter(|address| **address != latest.address.ip()).collect();
        html! {
            header { (icon(host, GroupBy::Host, 48)) h2 { (host.name) } }
            dl {
                dt { "App" } dd { (latest.program.bundle().name()) }
                @if !host.countries.is_empty() { dt { "Country" } dd { @for country in &host.countries { (country) " " } } }
                dt { "Doorman" }
                dd {
                    @if latest.action == Action::Block {
                        @let to = latest.place();
                        a.quiet.why aria-label={ "Why was " (to) " blocked?" } href=(why::link(&latest.program.bundle(), &to, Some(&self.address))) { "Why?" }
                    }
                    @match (latest.action, &latest.list) {
                        (Action::Allow, _) => { "allowed it" }
                        (Action::Block, None) => { "blocked it" }
                        (Action::Block, Some(list)) => { "blocked it, because of the list " (title(list)) }
                    }
                }
                dt { "Times" } dd { (host.count) }
                @if host.open_times.seconds().is_some() {
                    dt { "Duration" } dd { (time_open(&host.open_times, host.lines.iter().any(|line| line.is_open))) }
                    dt { "Download" } dd { (size(host.received)) }
                    dt { "Upload" } dd { (size(host.sent)) }
                }
                @if host.downloaded.max_speed() > 0 {
                    dt { "Max speed" } dd { (speeds(host.downloaded, host.speed, self.selection.filter.speed_unit)) }
                }
                dt { "Last" } dd { (self.time(host.last)) }
                dt { "Address" } dd { (latest.address) @if !others.is_empty() { small { "also " (list(others)) } } }
                @if latest.path.is_some() { dt { "Page" } dd { (latest.url().unwrap_or_default()) } }
                dt { "Program" } dd { (latest.program) }
                @if let Some(signer) = line.signatures.signer() {
                    dt { "Signed by" }
                    dd {
                        (signer.label())
                        @if let Some(moment) = line.signatures.answered() { small { "Checked " (self.time_in_text(moment)) } }
                        @if let Some((moment, failure)) = line.signatures.newer_failure() {
                            small { (failure.label()) ", " (self.time_in_text(*moment)) }
                        }
                    }
                }
                @if !latest.started_by.is_empty() { dt { "Started by" } dd { (short_names(&latest.started_by)) } }
            }
            @if let Some(limit) = self.limit(line) {
                div.buttons { a.button href=(limit) aria-label={ "Pause large downloads from " (host.name) } { "Pause large downloads…" } }
            }
        }
    }
}

fn below(path: &[String], name: &str) -> Vec<String> {
    path.iter().cloned().chain([name.to_string()]).collect()
}

fn has_icon(kind: GroupBy) -> bool {
    matches!(kind, GroupBy::App | GroupBy::Site | GroupBy::Host)
}

/// That of the app or the site. A host has that of its site.
pub(super) fn icon(entry: &Group, kind: GroupBy, size: u32) -> Html {
    let latest = entry.lines.first().filter(|_| has_icon(kind)).map(|line| &line.latest);
    let of = latest.map(|latest| match (kind, &latest.host) {
        (GroupBy::App, _) => ("app", latest.program.bundle().to_string()),
        (_, Some(host)) => ("site", Site::of(host).home.to_string()),
        (_, None) => ("site", latest.address.ip().to_string()),
    });
    let address = of.map(|(kind, name)| Serializer::new(String::new()).append_pair(kind, &name).finish());
    html! {
        @if let Some(address) = address { img src={ "icon?" (address) } alt="" width=(size) height=(size) loading="lazy"; }
    }
}
