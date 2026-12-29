//! The page with the switches for blocklists, and the page of a list that someone imports.

use std::fs;
use std::io;

use form_urlencoded::byte_serialize;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, words};
use crate::changes::NOT_A_LIST;
use crate::snapshot::is_saved_state;
use crate::{
    BlocklistStatus, Coverage, Days, Difference, LIST_FORMAT, LineCoverage, ListName, ListSource, ListsInUse, Mode,
    Moment, OwnList, OwnLists, PublicList, Purpose, format_for_ai,
};

const DAYS_OF_LOG: u32 = 30;
/// After so many days, it looks as if nobody looks after a list any more.
const OLD: i64 = 30;

/// All lists, and what the firewall knows about those in use.
struct Lists {
    known: Vec<(ListSource, bool)>,
    status: Vec<BlocklistStatus>,
    now: Moment,
}

/// A list on its page, before someone saves it.
#[derive(Clone)]
pub(super) struct Draft {
    list: OwnList,
    /// None if it is a new one.
    saved_as: Option<ListName>,
}

impl<D: Desktop> Pages<D> {
    /// Without a change to make, this only says which page the address is for.
    pub(super) fn change_blocklists(&self, query: &Query) -> Result<Page, String> {
        let own = OwnLists::new(self.profiles.file_in_use());
        if let Some(place) = query.text("import") {
            let (text, place) = match place {
                "file" => (self.desktop.open_file()?, "in this file"),
                _ => (Some(self.desktop.paste().unwrap_or_default()), "on the clipboard"),
            };
            let Some(text) = text else { return Ok(Page::Blocklists(None)) };
            if is_saved_state(&text) {
                return Err(NOT_A_LIST.to_string());
            }
            let list = OwnList::from(text.as_str());
            if text.contains(LIST_FORMAT.as_str()) {
                return Err("This is the question for the AI. Copy its answer instead.".to_string());
            }
            if list.lines().next().is_none() {
                return Err(format!("There is no block list {place}."));
            }
            *self.draft.borrow_mut() = Some(Draft { list, saved_as: None });
            return Ok(Page::List);
        }
        if let Some(name) = query.get::<ListName>("list") {
            let list = own.read(&name).map_err(|error| error.to_string())?;
            *self.draft.borrow_mut() = Some(Draft { list, saved_as: Some(name) });
            return Ok(Page::List);
        }
        if let Some(name) = query.text("save") {
            return self.save_draft(name, query);
        }
        if let Some(source) = query.get::<ListSource>("delete") {
            self.request(&[&"delete-blocklist", &source])?;
        }
        if query.has("update") {
            self.desktop.update_blocklists();
        }
        if query.has("format") {
            self.desktop.copy(&format_for_ai());
            return Ok(Page::Blocklists(Some("Copied. Paste it into a chat with an AI, and ask for a block list.")));
        }
        if let Some(purpose) = query.get::<Purpose>("reset") {
            self.use_usual_lists(purpose)?;
        }
        for (key, verb) in [("add-list", "add-blocklist"), ("remove-list", "remove-blocklist")] {
            if let Some(source) = query.text(key) {
                let mistake = |_| format!("“{source}” isn’t the address of a list. That starts with https://.");
                let source: ListSource = source.parse().map_err(mistake)?;
                self.request(&[&verb, &source])?;
            }
        }
        Ok(Page::Blocklists(None))
    }

    /// First those that are missing. If a purpose had none for a moment, it would be off.
    fn use_usual_lists(&self, purpose: Purpose) -> Result<(), String> {
        let in_use = ListsInUse::new(self.profiles.file_in_use()).list().map_err(|error| error.to_string())?;
        let is_in_use = |list: &&PublicList| in_use.iter().any(|source| source.to_string() == list.address);
        let (usual, others): (Vec<_>, Vec<_>) = purpose.lists().iter().partition(|list| list.is_usual);
        let missing =
            usual.iter().filter(|list| !is_in_use(list)).map(|list| words(&[&"add-blocklist", &list.address]));
        let too_many =
            others.iter().filter(|list| is_in_use(list)).map(|list| words(&[&"remove-blocklist", &list.address]));
        self.request_all(&missing.chain(too_many).collect::<Vec<_>>())
    }

    /// Without the lines that someone has left out.
    fn save_draft(&self, name: &str, query: &Query) -> Result<Page, String> {
        let name: ListName = name.parse().map_err(|_| format!("“{name}” can’t be the name of a list."))?;
        let own = OwnLists::new(self.profiles.file_in_use());
        let mut list = {
            let draft = self.draft.borrow();
            let draft = draft.as_ref().ok_or("Import the list again.")?;
            if draft.saved_as.as_ref() != Some(&name) && own.read(&name).is_ok() {
                return Err(format!("There already is a list {name}. Choose another name."));
            }
            draft.list.clone()
        };
        let shown: Vec<usize> = list.coverage([]).lines.iter().map(|shown| shown.line.number).collect();
        shown.into_iter().filter(|number| !query.has(&key(*number))).for_each(|number| list.remove_line(number));
        if list.lines().next().is_none() {
            return Err("Choose at least one line.".to_string());
        }
        let folder = self.desktop.folder();
        let file = folder.join(format!("{name}.txt"));
        fs::create_dir_all(folder).and_then(|()| fs::write(&file, list.to_string())).map_err(|e| e.to_string())?;
        let result = self.request(&[&"import-blocklist", &name, &file.display()]);
        let _ = fs::remove_file(file);
        result?;
        let is_saved = own.read(&name).is_ok(); // unless someone cancelled that
        Ok(if is_saved { Page::Blocklists(None) } else { Page::List })
    }

    /// Someone who has just switched an address sees the others of the same purpose too.
    pub(super) fn blocklists_page(
        &self,
        query: &Query,
        note: Option<&str>,
        problem: Option<String>,
    ) -> io::Result<Html> {
        let switched = query.get("add-list").or_else(|| query.get("remove-list"));
        let switched = switched.filter(|source| matches!(source, ListSource::Address(_)));
        let changed = query.get("reset").or_else(|| switched.as_ref().and_then(ListSource::purpose));
        let rules = self.profiles.file_in_use();
        let own = OwnLists::new(rules);
        let lists = Lists {
            known: ListsInUse::new(rules).known()?,
            status: self.desktop.blocklists(),
            now: self.desktop.now(),
        };
        let added = lists.known.iter().map(|(source, _)| source).filter(|source| source.purpose().is_none());
        let added = added.filter(|source| matches!(source, ListSource::Address(_)));
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Blocklists(None)))
            main {
                h1 { "Blocklists" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(note) = note { p.note role="status" { (note) } }
                p { "Switch on what you don’t want. It is then blocked in every app." }
                h2.section { "Ready-made lists" }
                p { "These lists are public, and Doorman updates them every week." }
                ul { @for purpose in Purpose::ALL { (lists.purpose(purpose, changed == Some(purpose))) } }
                div.buttons { a.button href="?blocklists&update" { "Look for new versions now" } }
                h2.section { "Your own lists" }
                p { "An AI can write a list for you. Under Connections, click “Copy for an AI” and paste that into a chat. Then copy the answer, and import it here. You see what is on it before anything changes." }
                ul {
                    @for name in own.names()? {
                        @let source = ListSource::Own(name.clone());
                        li data-key=(name) {
                            (switch(&source, &name.to_string(), lists.uses(&source)))
                            span.app { strong { (name) } }
                            @match own.read(&name) {
                                Ok(list) => { span.amount { (count(list.lines().count(), "entry", "entries")) } }
                                Err(error) => { span.amount { (error) } }
                            }
                            a.quiet aria-label={ "Show " (name) } href=(link("list", &name)) { "Show" }
                            (delete(&source))
                        }
                    }
                }
                div.buttons {
                    a.button href="?blocklists&import=clipboard" { "Import from the clipboard" }
                    a.button href="?blocklists&import=file" { "Import a file…" }
                    a.quiet href="?blocklists&format" { "Copy the format for an AI" }
                }
                h2.section { "Other public lists" }
                ul { @for source in added { li data-key=(source) { (lists.address(source, None)) (delete(source)) } } }
                form {
                    input type="hidden" name="blocklists" value="";
                    label for="add-list" { "Another list" }
                    input id="add-list" type="text" name="add-list" aria-label="Another list, by its address" required placeholder="https://";
                    button.button { "Add this list" }
                }
                p { "This works with hosts files, lists of sites and most lists for ad blockers." }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// Shows the draft, and what it would have blocked.
    pub(super) fn list_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        // A copy, because the app shows other pages while it goes through a long log.
        let Some(Draft { list, saved_as }) = self.draft.borrow().clone() else {
            return self.blocklists_page(query, None, problem);
        };
        let own = OwnLists::new(self.profiles.file_in_use());
        let log = self.desktop.connections(Days::Last(DAYS_OF_LOG));
        let is_off = log.is_none();
        let Coverage { connections, covered, lines } = list.coverage(log.into_iter().flatten());
        let count_of_lines = list.lines().count();
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::List))
            main {
                h1 { @if let Some(name) = &saved_as { (name) } @else { "Import a block list" } }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p {
                    @if is_off {
                        "Doorman is off, so it can’t say what this would have blocked."
                    } @else {
                        "It covers " (grouped(covered)) " of the " (count(connections, "connection", "connections")) " of the last " (DAYS_OF_LOG) " days."
                    }
                }
                form.list {
                    input type="hidden" name="blocklists" value="";
                    div.settings {
                        @if let Some(name) = &saved_as {
                            input type="hidden" name="save" value=(name);
                            button.button { "Save without the lines that are off" }
                            a.quiet href=(link("delete", name)) { "Delete this list" }
                        } @else {
                            input type="text" name="save" required maxlength="64" aria-label="Name" value=(free_name(&list, &own)?);
                            button.button { "Add this list" }
                        }
                    }
                    table.lines {
                        tr { th {} th { "What to block" } th.number { "Last " (DAYS_OF_LOG) " days" } }
                        @for line in &lines { (row(line)) }
                    }
                }
                @if count_of_lines > lines.len() { p { "The page shows the first " (lines.len()) " of " (count(count_of_lines, "line", "lines")) "." } }
                @if !list.mistakes.is_empty() {
                    h2.section { "Lines that Doorman can’t use" }
                    ul {
                        @for (number, text, mistake) in &list.mistakes {
                            li { span.app { strong { (text) } small { "Line " (number) ". " (mistake) } } }
                        }
                    }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

impl Lists {
    fn uses(&self, source: &ListSource) -> bool {
        self.known.iter().any(|(other, is_in_use)| *is_in_use && other == source)
    }

    /// Of a list in use.
    fn status(&self, source: &ListSource) -> Option<&BlocklistStatus> {
        self.status.iter().find(|status| status.source == *source).filter(|_| self.uses(source))
    }

    /// The list for a purpose, which opens to show where it comes from.
    fn purpose(&self, purpose: Purpose, is_open: bool) -> Html {
        let lists: Vec<(ListSource, &PublicList)> =
            purpose.lists().iter().filter_map(|list| Some((list.address.parse().ok()?, list))).collect();
        let chosen: Vec<&ListSource> = lists.iter().map(|(source, _)| source).filter(|list| self.uses(list)).collect();
        let source = ListSource::Purpose(purpose);
        let status = self.status.iter().find(|status| status.source == source).filter(|_| !chosen.is_empty());
        let entries: usize = chosen.iter().filter_map(|list| Some(self.status(list)?.entries)).sum();
        let is_usual = lists.iter().all(|(source, list)| self.uses(source) == list.is_usual);
        html! {
            li data-key=(purpose) {
                (switch(&source, &purpose.to_string(), !chosen.is_empty()))
                span.app {
                    strong { (purpose) }
                    @if let Some(BlocklistStatus { problem: Some(problem), .. }) = status {
                        small { "Couldn’t download its lists. " (problem) }
                    } @else if let Some(status) = status {
                        small {
                            @if status.entries == 0 && status.waits { "Doorman is downloading its lists." }
                            @else { (without_duplicates(status.entries, entries)) }
                        }
                    }
                }
                details open[is_open] {
                    summary aria-label={ "Addresses of " (purpose) } {
                        @if !chosen.is_empty() { (chosen.len()) " of " } (count(lists.len(), "list", "lists"))
                    }
                    ul { @for (source, list) in &lists { li { (self.address(source, Some(list.name))) } } }
                    @if !chosen.is_empty() && !is_usual {
                        a.quiet aria-label={ "Reset the lists for " (purpose) } href=(link("reset", purpose)) { "Reset to Doorman’s own choice" }
                    }
                }
            }
        }
    }

    /// A public list, with a switch.
    fn address(&self, source: &ListSource, name: Option<&str>) -> Html {
        let address = source.to_string();
        let status = self.status(source);
        html! {
            (switch(source, name.unwrap_or(&address), self.uses(source)))
            span.app {
                strong { (name.unwrap_or(&address)) }
                @if name.is_some() { small { (address) } }
                @if let Some(status) = status { (self.state(status)) }
            }
            @if let Some(BlocklistStatus { entries: entries @ 1.., .. }) = status {
                span.amount { (count(*entries, "entry", "entries")) }
            }
        }
    }

    /// Whether somebody still looks after the list, such as `Changed today: 120 added, 15 removed. Checked 14:03.`
    fn state(&self, status: &BlocklistStatus) -> Html {
        let BlocklistStatus { updated, changed, difference, waits, problem, .. } = status;
        let today = self.now.day;
        let is_old = changed.is_some_and(|changed| today.number() - changed.number() > OLD);
        let change = match (changed, difference) {
            (None, _) => String::new(),
            (Some(changed), _) if is_old => format!("No change since {}. ", changed.brief(today)),
            (Some(changed), None) => format!("Changed {}. ", changed.brief(today)),
            (Some(changed), Some(Difference { added, removed })) => {
                format!("Changed {}: {} added, {} removed. ", changed.brief(today), grouped(*added), grouped(*removed))
            }
        };
        html! {
            @if *waits {
                small { "Doorman is asking for the latest version." }
            } @else if let Some(problem) = problem {
                small { "Couldn’t download it. " (problem) }
            } @else if let Some(updated) = updated {
                small.old[is_old] { (change + "Checked " + &updated.brief(self.now) + ".") }
            }
        }
    }
}

/// Such as "522,190 entries, without 373,899 duplicates".
fn without_duplicates(entries: usize, with_duplicates: usize) -> String {
    let duplicates = with_duplicates.saturating_sub(entries);
    let without = match duplicates {
        0 => String::new(),
        _ => format!(", without {}", count(duplicates, "duplicate", "duplicates")),
    };
    count(entries, "entry", "entries") + &without
}

/// A line of the draft, with the programs that it would have stopped.
fn row(coverage: &LineCoverage) -> Html {
    let LineCoverage { line, connections, .. } = coverage;
    html! {
        tr {
            td { input type="checkbox" name=(key(line.number)) aria-label=(line.text) checked; }
            td { strong { (line.text) } @if !line.comment.is_empty() { small { (line.comment) } } }
            td.number {
                @if *connections == 0 { "never" } @else { (grouped(*connections)) }
                @for names in coverage.names() { small { (names) } }
            }
        }
    }
}

/// The box of a line in the form.
fn key(number: usize) -> String {
    format!("line-{number}")
}

/// The name that the list gives itself, or one with a number if there already is such a list.
fn free_name(list: &OwnList, own: &OwnLists) -> io::Result<String> {
    let taken: Vec<String> = own.names()?.iter().map(ToString::to_string).collect();
    let name = list.name.as_ref().map_or("My list".to_string(), ToString::to_string);
    let with_number = (2..).map(|number| format!("{name} {number}"));
    let mut names = std::iter::once(name.clone()).chain(with_number);
    Ok(names.find(|name| !taken.contains(name)).expect("there are enough numbers"))
}

fn switch(source: &ListSource, label: &str, is_chosen: bool) -> Html {
    let change = if is_chosen { "remove-list" } else { "add-list" };
    html! { a.switch role="checkbox" aria-checked=(is_chosen) aria-label=(label) href=(link(change, source)) {} }
}

/// macOS asks for the password first, with the name of the list.
fn delete(source: &ListSource) -> Html {
    html! { a.quiet aria-label={ "Delete " (source) } href=(link("delete", source)) { "Delete" } }
}

fn link(key: &str, value: impl ToString) -> String {
    format!("?blocklists&{key}={}", byte_serialize(value.to_string().as_bytes()).collect::<String>())
}

/// Such as "91,974 entries".
fn count(number: usize, one: &str, many: &str) -> String {
    format!("{} {}", grouped(number), if number == 1 { one } else { many })
}

/// Such as 91,974.
pub(super) fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev().map(|group| str::from_utf8(group).expect("digits"));
    groups.collect::<Vec<_>>().join(",")
}
