//! The page with the settings, in both modes.

use std::{io, mem};

use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, words};
use crate::{
    Day, KeepLog, LogLimit, LogSize, MenuData, Mode, Moment, OS, PC, Reset, Setting, Settings, SpeedUnit, StrictMode,
    Theme, Warnings, for_this_system, size,
};

/// Each with its title, what it is about, what a click does, and the text to click.
const RESETS: [(Reset, &str, &str, &str, &str); 4] = [
    (
        Reset::Settings,
        "Settings",
        "The theme, the speeds, the data in the menu, the warnings, and how much of the log stays",
        "Reset these settings",
        "Reset",
    ),
    (
        Reset::Rules,
        "Rules",
        "All rules, profiles, limits and lists. Every app can connect then.",
        "Reset the rules",
        "Reset…",
    ),
    (
        Reset::History,
        "History",
        "The log of connections and the data use. Data limits start again.",
        "Delete the history",
        "Delete…",
    ),
    (Reset::Everything, "Everything", "All of this, as if Doorman were new", "Reset everything", "Reset…"),
];

impl<D: Desktop> Pages<D> {
    pub(super) fn settings(&self) -> Settings {
        Settings::load(&self.desktop.folder())
    }

    /// Without a password, because this changes only how things look.
    pub(super) fn change_setting(&self, name: &str, value: &str) -> Result<(), String> {
        let mut settings = self.settings();
        settings.set(Setting::parse(name, value)?);
        settings.save(&self.desktop.folder()).map_err(|error| error.to_string())
    }

    /// Returns what there is to say about it, which is nothing if someone has cancelled that.
    pub(super) fn reset(&self, what: Reset) -> Result<Option<&'static str>, String> {
        let note = match what {
            Reset::Settings => return self.reset_settings().map(|()| None),
            Reset::Rules => "Doorman has the rules of the first day. Every app can connect now.",
            Reset::History => "The log and the data use are empty now.",
            Reset::Everything => "Doorman is as on the first day.",
        };
        if !self.ask(&words(&[&"reset", &what]))? {
            return Ok(None);
        }
        what.for_user(&self.desktop.folder()).map_err(|error| error.to_string())?;
        Ok(Some(note))
    }

    /// Only those on this page. The mode and the pin of the menu are elsewhere.
    fn reset_settings(&self) -> Result<(), String> {
        let Settings { speed_unit, menu_data, theme, warnings, .. } = Settings::default();
        let settings = Settings { speed_unit, menu_data, theme, warnings, ..self.settings() };
        if settings == self.settings() && self.log_limit() == KeepLog::default().into() {
            return Ok(());
        }
        self.keep_state()?;
        settings.save(&self.desktop.folder()).map_err(|error| error.to_string())?;
        self.limit_log(KeepLog::default())
    }

    fn log_limit(&self) -> LogLimit {
        LogLimit::load(self.profiles.file_in_use())
    }

    /// The log is for the whole Mac, so only an administrator changes this.
    pub(super) fn limit_log(&self, choice: KeepLog) -> Result<(), String> {
        if self.log_limit() == choice.into() {
            return Ok(());
        }
        let command = format!("keep-log {choice}");
        self.request_all(&[command.split(' ').map(str::to_string).collect()])
    }

    pub(super) fn settings_page(
        &self,
        query: &Query,
        note: Option<&str>,
        mode: Mode,
        problem: Option<String>,
    ) -> io::Result<Html> {
        let Settings { speed_unit, menu_data, theme, warnings, .. } = self.settings();
        let is_simple = mode == Mode::Simple;
        let title = |data| match data {
            MenuData::Session => "Current session",
            MenuData::Today => "Today",
            MenuData::Month => "This month",
        };
        let (limit, log) = (self.log_limit(), self.desktop.log_size());
        let is_strict = StrictMode::is_on(self.profiles.file_in_use());
        // People have to scroll to these buttons, and wouldn't see the answer at the top.
        let is_far_down = query.has("state") || query.has("reset");
        let nothing = html! {};
        let answer = html! {
            @if let Some(problem) = &problem { (problem_note(problem)) }
            @if let Some(note) = note { p.note role="status" { (note) } }
        };
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &Page::Settings(None))) }
            main.simple[is_simple] {
                h1 { "Settings" }
                @if !is_far_down { (answer) }
                h2.section { "Theme" }
                @let like = for_this_system("Like the Mac");
                div.kinds role="radiogroup" aria-label="Theme" {
                    @for (choice, title) in [(Theme::System, &*like), (Theme::Light, "Light"), (Theme::Dark, "Dark")] {
                        a role="radio" aria-checked=(choice == theme) href={ "?settings&theme=" (choice) } { (title) }
                    }
                }
                h2.section { "Speeds" }
                div.kinds role="radiogroup" aria-label="Unit of speeds" {
                    @for unit in SpeedUnit::ALL {
                        a role="radio" aria-checked=(unit == speed_unit) href={ "?settings&speeds=" (unit) } { (unit) }
                    }
                }
                p { "Internet providers use Mbit/s. 8 Mbit/s are 1 MB/s." }
                h2.section { "Data in the menu" }
                div.kinds role="radiogroup" aria-label="Data in the menu" {
                    @for data in MenuData::ALL {
                        a role="radio" aria-checked=(data == menu_data) href={ "?settings&menu-data=" (data) } { (title(data)) }
                    }
                }
                p { "A click on the total in the menu changes this too." }
                h2.section { "Warnings" }
                div.kinds role="radiogroup" aria-label="Warnings" {
                    @for (choice, title) in [
                        (Warnings::Off, "No warnings"),
                        (Warnings::List, "In the window"),
                        (Warnings::Notify, "Also as notifications"),
                    ] {
                        a role="radio" aria-checked=(choice == warnings) href={ "?settings&warnings=" (choice) } { (title) }
                    }
                }
                p { "Notifications only come for names that imitate a well-known site, and for apps that try to reach a site on a list against scams." }
                @if cfg!(windows) && (!is_simple || is_strict) { (strict_mode(is_strict)) }
                (old_data(&limit, log.as_ref(), self.desktop.now()))
                @if asks_to_keep_all(query) && !limit.is_forever() { (warning(log.as_ref())) }
                (self.state_section(if query.has("state") { &answer } else { &nothing }))
                (self.loading_dialog())
                h2.section { "Reset" }
                @if query.has("reset") { (answer) }
                p { "Go back to how Doorman was on the first day. " (OS) " asks you before anything is deleted. Doorman saves what was there before, except for the history." }
                ul {
                    @for (what, title, text, label, button) in RESETS {
                        li {
                            span.app { strong { (title) } small { (text) } }
                            a.quiet aria-label=(label) href={ "?settings&reset=" (what) } { (button) }
                        }
                    }
                }
                h2.section { "Uninstall" }
                p { "This removes Doorman from your " (PC) ", with its log and the data use. Every app can connect then." }
                form.settings {
                    input type="hidden" name="settings" value="";
                    input type="hidden" name="uninstall" value="";
                    label { input type="checkbox" name="everything" value="on"; "Delete my rules, profiles and lists too" }
                    button.button { "Uninstall Doorman…" }
                }
                @if is_simple { div.buttons { a.button href="?" { "Done" } } }
                (mode_switch(mode, false))
            }
        })
    }
}

fn strict_mode(is_on: bool) -> Html {
    html! {
        h2.section id="strict" { "Strict mode" }
        ul {
            li {
                span.app {
                    strong { "Nothing connects while Doorman can’t check it" }
                    small {
                        "Some VPNs and a mobile hotspot keep apps from Doorman. Usually, they can connect then, except \
                         for those that you block. With this, none of them can. That is also so after a crash of Doorman."
                    }
                }
                a.switch role="checkbox" aria-checked=(is_on) aria-label="Strict mode"
                    href={ "?settings&strict=" (if is_on { "off" } else { "on" }) "#strict" } {}
            }
        }
    }
}

/// Whether someone wants to keep everything, and hasn't read yet what that means.
pub(super) fn asks_to_keep_all(query: &Query) -> bool {
    query.get("keep-log") == Some(KeepLog::Forever) && !query.has("sure")
}

/// The choices for when old data goes. Someone can have chosen any other value in Terminal.
fn old_data(limit: &LogLimit, log: Option<&LogSize>, now: Moment) -> Html {
    let times = [KeepLog::days(7), KeepLog::days(30), KeepLog::days(90), KeepLog::days(365)];
    let sizes = [100, 500, 2_000, 10_000].map(|size| KeepLog::Size(size * 1_000_000));
    let kinds =
        [("By time", KeepLog::default(), &times[..]), ("By size", sizes[0], &sizes), ("Never", KeepLog::Forever, &[])];
    let is_same_kind = |other: KeepLog| mem::discriminant(&other) == mem::discriminant(&limit.choice);
    let href = |choice: KeepLog| format!("?settings&keep-log={choice}#log");
    html! {
        h2.section id="log" { "Old data" }
        p { "Doorman keeps your connections, and how much data each app and each site has used. When should it delete the oldest?" }
        ul.old-data role="radiogroup" aria-label="When old data is deleted" {
            @for (title, first, choices) in kinds {
                @let is_chosen = is_same_kind(first);
                @let other = Some(limit.choice).filter(|choice| is_chosen && !choices.contains(choice) && !limit.is_forever());
                li {
                    a.kind role="radio" aria-checked=(is_chosen) href=(href(if is_chosen { limit.choice } else { first })) { (title) }
                    @if !choices.is_empty() {
                        div.kinds {
                            @for choice in choices.iter().copied().chain(other) {
                                a role="radio" aria-checked=(choice == limit.choice) href=(href(choice)) { (choice) }
                            }
                        }
                    }
                }
            }
        }
        @if limit.is_forever() { p.problem { (limit.rule()) @if let Some(log) = log { " " (limit.state(log, now)) } } }
        @else {
            p {
                @if let Some(log) = log { (limit.state(log, now)) " " }
                @if let Some(net) = limit.safety_net() { (net) }
            }
            @if let Some(first) = log.and_then(LogSize::first) {
                p { a.quiet href=(connections_from(first, now.day)) { "Look at the oldest ones, or save them…" } }
            }
        }
        p { "Terminal takes any other time or size, such as " code { "doorman keep-log 60 days" } " or " code { "doorman keep-log 5 GB" } "." }
    }
}

/// Leads to the first week of the log.
fn connections_from(first: Day, today: Day) -> String {
    let last = first.in_days(6).filter(|last| *last < today).unwrap_or(today);
    format!("?mode=advanced&connections&from={first}&to={last}")
}

/// Comes before macOS asks for the approval.
fn warning(log: Option<&LogSize>) -> Html {
    html! {
        div.dialog role="alertdialog" aria-modal="true" aria-labelledby="warning" aria-describedby="warning-text" {
            div {
                h2 id="warning" { "Keep everything?" }
                p id="warning-text" {
                    "The log then grows without end and can take a lot of disk space."
                    @if let Some(log) = log { " It has " (size(log.bytes())) " now." }
                }
                div.buttons {
                    a.button href="?settings&keep-log=forever&sure#log" { "Keep everything" }
                    a.button.cancel href="?settings#log" autofocus { "Cancel" }
                }
            }
        }
    }
}
