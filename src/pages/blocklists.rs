//! The page with the switches for blocklists, and the page of a list that someone imports.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;

use form_urlencoded::byte_serialize;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, brief, navigation, problem_note};
use crate::{
    AppPath, BlocklistStatus, Connection, End, LIST_FORMAT, Line, ListName, ListSource, ListsInUse, OwnList, OwnLists,
    format_for_ai,
};

/// Lists to choose from: https://github.com/StevenBlack/hosts
const SUGGESTIONS: [(&str, &str); 5] = [
    ("Ads, trackers and malware", "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts"),
    ("Gambling", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/gambling-only/hosts"),
    ("Adult sites", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/porn-only/hosts"),
    ("Social networks", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/social-only/hosts"),
    ("Fake news", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/fakenews-only/hosts"),
];
const DAYS_OF_LOG: u16 = 30;
/// More lines would make the page slow.
const LINES_SHOWN: usize = 500;

/// A list on its page, before someone saves it.
pub(super) struct Draft {
    list: OwnList,
    /// None if it is a new one.
    saved_as: Option<ListName>,
}

/// What people call a list, given the text that stands for it.
pub(super) fn title(source: &str) -> &str {
    SUGGESTIONS.iter().find(|(_, address)| *address == source).map_or(source, |(title, _)| title)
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
            let list = OwnList::from(text.as_str());
            if text.contains(LIST_FORMAT) {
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
        if let Some(name) = query.get::<ListName>("delete") {
            self.change_profiles(&format!("delete the list {name}"), &[&"delete-blocklist", &name])?;
        }
        if query.has("format") {
            self.desktop.copy(&format_for_ai());
            return Ok(Page::Blocklists(Some("Copied. Paste it into a chat with an AI, and ask for a block list.")));
        }
        for (key, verb, purpose) in [
            ("add-list", "add-blocklist", "block what is on this list"),
            ("remove-list", "remove-blocklist", "no longer block what is on this list"),
        ] {
            if let Some(source) = query.text(key) {
                let mistake = |_| format!("“{source}” isn’t the address of a list. That starts with https://.");
                let source: ListSource = source.parse().map_err(mistake)?;
                self.change_profiles(&format!("{purpose}:\n{source}"), &[&verb, &source])?;
            }
        }
        Ok(Page::Blocklists(None))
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
        let shown: Vec<usize> = list.lines().take(LINES_SHOWN).map(|line| line.number).collect();
        shown.into_iter().filter(|number| !query.has(&key(*number))).for_each(|number| list.remove_line(number));
        if list.lines().next().is_none() {
            return Err("Choose at least one line.".to_string());
        }
        let folder = self.desktop.folder();
        let file = folder.join(format!("{name}.txt"));
        fs::create_dir_all(folder).and_then(|()| fs::write(&file, list.to_string())).map_err(|e| e.to_string())?;
        let purpose = format!("block what is on the list {name}");
        let result = self.change_profiles(&purpose, &[&"import-blocklist", &name, &file.display()]);
        let _ = fs::remove_file(file);
        result?;
        let is_saved = own.read(&name).is_ok(); // unless someone cancelled that
        Ok(if is_saved { Page::Blocklists(None) } else { Page::List })
    }

    pub(super) fn blocklists_page(&self, note: Option<&str>, problem: Option<String>) -> io::Result<Html> {
        let rules = self.profiles.file_in_use();
        let (chosen, own) = (ListsInUse::new(rules).list()?, OwnLists::new(rules));
        let is_suggested = |address: &str| SUGGESTIONS.iter().any(|(_, suggestion)| *suggestion == address);
        let public = chosen.iter().filter_map(|source| match source {
            ListSource::Address(address) => Some(address.to_string()).filter(|address| !is_suggested(address)),
            ListSource::Own(_) => None,
        });
        let public: Vec<String> =
            SUGGESTIONS.map(|(_, address)| address.to_string()).into_iter().chain(public).collect();
        let status = self.desktop.blocklists();
        let now = self.desktop.now();
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Blocklists(None)))
            main {
                h1 { "Blocklists" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(note) = note { p.note role="status" { (note) } }
                p { "Doorman blocks what is on these lists for every app and in every profile. Only a rule that names a host or its domain comes first." }
                h2.section { "Your own lists" }
                p { "Under Connections, copy the log for an AI. It answers with a block list, which you copy and import here. You see what the list blocks before anything changes." }
                ul {
                    @for name in own.names()? {
                        li {
                            (switch(&name.to_string(), chosen.contains(&ListSource::Own(name.clone()))))
                            span.app { strong { (name) } }
                            @match own.read(&name) {
                                Ok(list) => { span.amount { (count(list.lines().count(), "entry", "entries")) } }
                                Err(error) => { span.amount { (error) } }
                            }
                            a.quiet aria-label={ "Show " (name) } href=(link("list", &name)) { "Show" }
                        }
                    }
                }
                div.buttons {
                    a.button href="?blocklists&import=clipboard" { "Import from the clipboard" }
                    a.button href="?blocklists&import=file" { "Import a file…" }
                    a.quiet href="?blocklists&format" { "Copy the format for an AI" }
                }
                h2.section { "Public lists" }
                ul {
                    @for address in &public {
                        @let is_chosen = chosen.iter().any(|source| source.to_string() == *address);
                        @let list = status.iter().find(|list| is_chosen && list.source.to_string() == *address);
                        li {
                            (switch(address, is_chosen))
                            span.app {
                                strong { (title(address)) }
                                @if title(address) != address { small { (address) } }
                                @if let Some(problem) = list.and_then(|list| list.problem.as_ref()) { small { "Couldn’t download it. " (problem) } }
                            }
                            @if let Some(BlocklistStatus { entries, updated: Some(updated), .. }) = list {
                                span.amount { (count(*entries, "entry", "entries")) small { "updated " (brief(End::At(*updated), now)) } }
                            }
                        }
                    }
                }
                form {
                    input type="hidden" name="blocklists" value="";
                    label for="add-list" { "Another list" }
                    input id="add-list" type="text" name="add-list" required placeholder="https://";
                    button.button { "Add this list" }
                }
                p { "Doorman reads hosts files, lists of domains, and the rules of ad blockers that are about whole domains, such as ||example.com^." }
            }
        })
    }

    /// Shows the draft, and what it would have blocked.
    pub(super) fn list_page(&self, problem: Option<String>) -> io::Result<Html> {
        let draft = self.draft.borrow();
        let Some(Draft { list, saved_as }) = draft.as_ref() else { return self.blocklists_page(None, problem) };
        let own = OwnLists::new(self.profiles.file_in_use());
        let log = self.desktop.connections(DAYS_OF_LOG).map(|log| {
            let mut counts = HashMap::<(Connection, Option<String>), usize>::new();
            log.into_iter().for_each(|line| *counts.entry((line.connection(), line.path)).or_default() += 1);
            counts
        });
        let all = log.iter().flatten().map(|(_, count)| count).sum();
        let entries = list.entries();
        let covered =
            log.iter().flatten().filter(|((connection, path), _)| entries.find(connection, path.as_deref()).is_some());
        let covered: usize = covered.map(|(_, count)| count).sum();
        let lines = list.lines().count();
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::List))
            main {
                h1 { @if let Some(name) = saved_as { (name) } @else { "Import a block list" } }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p {
                    @if log.is_some() {
                        "It covers " (covered) " of the " (count(all, "connection", "connections")) " of the last " (DAYS_OF_LOG) " days."
                    } @else {
                        "Doorman is off, so it can’t say what this would have blocked."
                    }
                }
                form.list {
                    input type="hidden" name="blocklists" value="";
                    div.settings {
                        @if let Some(name) = saved_as {
                            input type="hidden" name="save" value=(name);
                            button.button { "Save without the lines that are off" }
                            a.quiet href=(link("delete", name)) { "Delete this list" }
                        } @else {
                            input type="text" name="save" required maxlength="64" aria-label="Name" value=(free_name(list, &own)?);
                            button.button { "Add this list" }
                        }
                    }
                    table.lines {
                        tr { th {} th { "What to block" } th.number { "Last " (DAYS_OF_LOG) " days" } }
                        @for line in list.lines().take(LINES_SHOWN) { (row(line, log.iter().flatten())) }
                    }
                }
                @if lines > LINES_SHOWN { p { "The page shows the first " (LINES_SHOWN) " of " (count(lines, "line", "lines")) "." } }
                @if !list.mistakes.is_empty() {
                    h2.section { "Lines that Doorman can’t use" }
                    ul {
                        @for (number, text, mistake) in list.mistakes.iter().take(LINES_SHOWN) {
                            li { span.app { strong { (text) } small { "Line " (number) ". " (mistake) } } }
                        }
                    }
                }
            }
        })
    }
}

/// A line of the draft, with the programs that it would have stopped.
fn row<'a>(line: &Line, log: impl Iterator<Item = (&'a (Connection, Option<String>), &'a usize)>) -> Html {
    let covers = |connection: &Connection, path: &Option<String>| {
        line.entries.iter().any(|entry| entry.covers(connection, path.as_deref()))
    };
    let (mut times, mut programs) = (0, BTreeSet::new());
    for ((connection, _), count) in log.filter(|((connection, path), _)| covers(connection, path)) {
        times += count;
        programs.insert(&connection.app);
    }
    let names = |are_macos: bool| -> Vec<&str> {
        let is_wanted = |app: &&&AppPath| app.is_part_of_macos() == are_macos;
        let names: BTreeSet<&str> = programs.iter().filter(is_wanted).map(|app| app.name()).collect();
        names.into_iter().collect()
    };
    html! {
        tr {
            td { input type="checkbox" name=(key(line.number)) aria-label=(line.text) checked; }
            td { strong { (line.text) } @if !line.comment.is_empty() { small { (line.comment) } } }
            td.number {
                @if times == 0 { "never" } @else { (grouped(times)) }
                @if !names(false).is_empty() { small { (names(false).join(", ")) } }
                @if !names(true).is_empty() { small { "parts of macOS: " (names(true).join(", ")) } }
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

fn switch(source: &str, is_chosen: bool) -> Html {
    let change = if is_chosen { "remove-list" } else { "add-list" };
    html! { a.switch role="checkbox" aria-checked=(is_chosen) aria-label=(title(source)) href=(link(change, source)) {} }
}

fn link(key: &str, value: impl ToString) -> String {
    format!("?blocklists&{key}={}", byte_serialize(value.to_string().as_bytes()).collect::<String>())
}

/// Such as "91,974 entries".
fn count(number: usize, one: &str, many: &str) -> String {
    format!("{} {}", grouped(number), if number == 1 { one } else { many })
}

/// Such as 91,974.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev().map(|group| str::from_utf8(group).expect("digits"));
    groups.collect::<Vec<_>>().join(",")
}
