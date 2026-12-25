//! The page with the settings for how the menu and the window look.

use std::io;

use maud::{Html, html};

use super::{Desktop, Page, Pages, mode_switch, navigation, problem_note, words};
use crate::{KeepLog, LogLimit, MenuData, Mode, Setting, Settings, SpeedUnit, size};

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

    /// Back to how what this page shows was at first. The mode and the pin of the menu are elsewhere.
    pub(super) fn reset_settings(&self) -> Result<(), String> {
        let Settings { speed_unit, menu_data, .. } = Settings::default();
        let settings = Settings { speed_unit, menu_data, ..self.settings() };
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

    pub(super) fn settings_page(&self, problem: Option<String>) -> io::Result<Html> {
        let Settings { speed_unit, menu_data, .. } = self.settings();
        let title = |data| match data {
            MenuData::Session => "Current session",
            MenuData::Today => "Today",
            MenuData::Month => "This month",
        };
        let limit = LogLimit::load(self.profiles.file_in_use());
        let first = Settings::default();
        let is_changed = (speed_unit, menu_data, limit) != (first.speed_unit, first.menu_data, LogLimit::default());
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
            (navigation(&self.profiles.list()?, &Page::Settings))
            main {
                h1 { "Settings" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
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
                h2.section { "Log of connections" }
                div.controls {
                    (choices("Time that connections stay", [7, 14, 30].map(KeepLog::Days), KeepLog::Days(limit.days)))
                    (choices("Size of the log", [20, 100, 500].map(|size| KeepLog::Bytes(size * 1_000_000)), KeepLog::Bytes(limit.bytes)))
                }
                p {
                    "Doorman deletes what is older, or what is too much."
                    @if let Some(bytes) = self.desktop.log_size() { " The log has " (size(bytes)) " now." }
                }
                @if is_changed { div.buttons { a.button href="?settings&reset" { "Reset these settings" } } }
                h2.section { "Uninstall" }
                p { "This removes Doorman from your Mac, with its log and the data use. Every app can connect then." }
                form.settings {
                    input type="hidden" name="settings" value="";
                    input type="hidden" name="uninstall" value="";
                    label { input type="checkbox" name="everything" value="on"; "Delete my rules, profiles and lists too" }
                    button.button { "Uninstall Doorman…" }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}
