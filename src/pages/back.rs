//! Where an explanation leads back to.

use super::connections::Selection;
use super::{Page, Query, page_address};
use crate::{AppPath, Mode, SpeedUnit};

/// The page that someone came from, as they left it. It only shows something, whatever the address asks for.
pub(super) enum Back {
    /// The simple window.
    Home,
    Connections(Box<Selection>),
    /// Of one app or all of them.
    Privacy(Option<AppPath>),
    Warnings,
}

impl Back {
    /// `back` in the query is the address of that page. Someone who came from the menu sees what was blocked.
    pub(super) fn of(query: &Query, mode: Mode, unit: SpeedUnit) -> Self {
        let from = Query::of(query.text("back").unwrap_or_default());
        let connections = |query: &Query| Self::Connections(Box::new(Selection::of(query, unit)));
        match mode {
            _ if from.has("warning") => Self::Warnings,
            Mode::Simple => Self::Home,
            Mode::Advanced if from.has("connections") => connections(&from),
            Mode::Advanced if from.has("privacy") => Self::Privacy(from.get("app")),
            Mode::Advanced => connections(&Query::of("?connections&days=30&only=blocked")),
        }
    }

    pub(super) fn address(&self) -> String {
        match self {
            Self::Home => "?".to_string(),
            Self::Connections(selection) => selection.address(None),
            Self::Privacy(app) => {
                let app = app.as_ref().map(|app| ("app", app.as_str()));
                page_address([("privacy", "")].into_iter().chain(app))
            }
            Self::Warnings => page_address([("warning", "")]),
        }
    }

    /// The one in the list at the side.
    pub(super) fn page(&self) -> Page {
        if matches!(self, Self::Privacy(_) | Self::Warnings) { Page::Privacy } else { Page::Connections }
    }
}
