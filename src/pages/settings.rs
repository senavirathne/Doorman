//! The page with the settings for how the menu and the window look.

use std::io;

use maud::{Html, html};

use super::{Desktop, Page, Pages, mode_switch, navigation, problem_note};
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

    /// The log is for the whole Mac, so only an administrator changes this.
    pub(super) fn limit_log(&self, limit: &str) -> Result<(), String> {
        let limit: KeepLog = limit.parse().map_err(|_| format!("“{limit}” isn’t a time or a size."))?;
        let purpose = match limit {
            KeepLog::Days(_) => format!("delete connections from the log after {limit}"),
            KeepLog::Bytes(_) => format!("delete the oldest connections once the log is larger than {limit}"),
        };
        let text = limit.to_string();
        let (number, unit) = text.split_once(' ').unwrap_or_default();
        self.change_profiles(&purpose, &[&"keep-log", &number, &unit])
    }

    pub(super) fn settings_page(&self, problem: Option<String>) -> io::Result<Html> {
        let Settings { speed_unit, menu_data, .. } = self.settings();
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
                p { "Internet providers and streaming sites count in megabits. 8 Mbit/s are 1 MB/s." }
                h2.section { "Data in the menu" }
                div.kinds role="radiogroup" aria-label="Data in the menu" {
                    @for data in MenuData::ALL {
                        a role="radio" aria-checked=(data == menu_data) href={ "?settings&menu-data=" (data) } { (title(data)) }
                    }
                }
                p { "You can also click the total in the menu. A session lasts as long as this Mac stays on one network, such as a dongle’s." }
                h2.section { "Log of connections" }
                div.controls {
                    (choices("Time that connections stay", [7, 14, 30].map(KeepLog::Days), KeepLog::Days(limit.days)))
                    (choices("Size of the log", [20, 100, 500].map(|size| KeepLog::Bytes(size * 1_000_000)), KeepLog::Bytes(limit.bytes)))
                }
                p {
                    "Doorman deletes older connections, and the oldest ones once the log is larger."
                    @if let Some(bytes) = self.desktop.log_size() { " It has " (size(bytes)) " now." }
                    " The daily sums of the apps stay for a year, which takes about 1 MB."
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}
