//! The page with the settings, in both modes.

use std::io;

use maud::{Html, html};

use super::{Desktop, Page, Pages, mode_switch, navigation, problem_note, words};
use crate::{KeepLog, LogLimit, MenuData, Mode, Reset, Setting, Settings, SpeedUnit, Theme, Warnings, size};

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
        if !self.desktop.change(&words(&[&"reset", &what]))? {
            return Ok(None);
        }
        what.for_user(&self.desktop.folder()).map_err(|error| error.to_string())?;
        Ok(Some(note))
    }

    /// Only those on this page. The mode and the pin of the menu are elsewhere.
    fn reset_settings(&self) -> Result<(), String> {
        let Settings { speed_unit, menu_data, theme, warnings, .. } = Settings::default();
        let settings = Settings { speed_unit, menu_data, theme, warnings, ..self.settings() };
        settings.save(&self.desktop.folder()).map_err(|error| error.to_string())?;
        let (now, first) = (LogLimit::load(self.profiles.file_in_use()), LogLimit::default());
        let limits = [
            (now.days != first.days).then_some(KeepLog::Days(first.days)),
            (now.bytes != first.bytes).then_some(KeepLog::Bytes(first.bytes)),
        ];
        let commands = limits.into_iter().flatten().map(|limit| words(&[&"keep-log", &limit]));
        self.request_all(&commands.collect::<Vec<_>>())
    }

    /// The log is for the whole Mac, so only an administrator changes this.
    pub(super) fn limit_log(&self, limit: &str) -> Result<(), String> {
        let limit: KeepLog = limit.parse().map_err(|_| format!("“{limit}” isn’t a time or a size."))?;
        let text = limit.to_string();
        let (number, unit) = text.split_once(' ').unwrap_or_default();
        self.request(&[&"keep-log", &number, &unit])
    }

    pub(super) fn settings_page(&self, note: Option<&str>, mode: Mode, problem: Option<String>) -> io::Result<Html> {
        let Settings { speed_unit, menu_data, theme, warnings, .. } = self.settings();
        let is_simple = mode == Mode::Simple;
        let title = |data| match data {
            MenuData::Session => "Current session",
            MenuData::Today => "Today",
            MenuData::Month => "This month",
        };
        let limit = LogLimit::load(self.profiles.file_in_use());
        // Someone can have set any other value in Terminal.
        let choices = |title: &str, choices: [KeepLog; 3], now: KeepLog| {
            let other = Some(now).filter(|now| !choices.contains(now));
            html! {
                div.kinds role="radiogroup" aria-label=(title) {
                    @for choice in choices.into_iter().chain(other) {
                        a role="radio" aria-checked=(choice == now) href={ "?settings&keep-log=" (choice) } { (choice) }
                    }
                }
            }
        };
        Ok(html! {
            @if !is_simple { (navigation(&self.profiles.list()?, &Page::Settings(None))) }
            main.simple[is_simple] {
                h1 { "Settings" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                @if let Some(note) = note { p.note role="status" { (note) } }
                h2.section { "Theme" }
                div.kinds role="radiogroup" aria-label="Theme" {
                    @for (choice, title) in [(Theme::System, "Like the Mac"), (Theme::Light, "Light"), (Theme::Dark, "Dark")] {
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
                        (Warnings::List, "Under Privacy"),
                        (Warnings::Notify, "Also as notifications"),
                    ] {
                        a role="radio" aria-checked=(choice == warnings) href={ "?settings&warnings=" (choice) } { (title) }
                    }
                }
                p { "Notifications only come for names that imitate a well-known site, and for apps that try to reach a site on a list against scams." }
                h2.section { "Log of connections" }
                div.controls {
                    (choices("Time that connections stay", [7, 14, 30].map(KeepLog::Days), KeepLog::Days(limit.days)))
                    (choices("Size of the log", [20, 100, 500].map(|size| KeepLog::Bytes(size * 1_000_000)), KeepLog::Bytes(limit.bytes)))
                }
                p {
                    "Doorman deletes what is older, or what is too much."
                    @if let Some(bytes) = self.desktop.log_size() { " The log has " (size(bytes)) " now." }
                }
                h2.section { "Reset" }
                p { "Go back to how Doorman was on the first day. macOS asks you before anything is deleted." }
                ul {
                    @for (what, title, text, label, button) in RESETS {
                        li {
                            span.app { strong { (title) } small { (text) } }
                            a.quiet aria-label=(label) href={ "?settings&reset=" (what) } { (button) }
                        }
                    }
                }
                h2.section { "Uninstall" }
                p { "This removes Doorman from your Mac, with its log and the data use. Every app can connect then." }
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
