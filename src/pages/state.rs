//! The part of the settings where people save all that they have set up, and load it again.

use std::fs;
use std::path::PathBuf;

use maud::{Html, html};

use super::{Desktop, Pages, Query, words};
use crate::{Moment, Preview, Snapshot, Snapshots, for_this_system, read_text};

/// So many that Doorman has saved by itself.
const SHOWN: usize = 5;
const PRIVATE: &str = "The file shows which apps and sites you use, so keep it private.";
const SAVED: &str = "Saved. The file shows which apps and sites you use, so keep it private.";

/// A state on the page, until someone loads it.
pub(super) struct Loading {
    state: Snapshot,
    preview: Preview,
}

impl<D: Desktop> Pages<D> {
    /// Returns what there is to say about it. The address says what to do, or names one that Doorman has saved.
    pub(super) fn change_state(&self, query: &Query) -> Result<Option<&'static str>, String> {
        let loading = self.loading.take();
        let text = match query.text("state") {
            None => return Ok(None),
            Some("save") => return self.save_state(),
            Some("load") => return loading.map_or(Ok(None), |loading| self.load(loading.state)),
            Some("file") => self.desktop.open_file()?,
            Some(name) => {
                let saved =
                    self.saved_states().into_iter().find(|(_, file)| file.file_stem().is_some_and(|stem| stem == name));
                saved.map(|(_, file)| read_text(&file)).transpose().map_err(|error| error.to_string())?
            }
        };
        if let Some(text) = text {
            let state: Snapshot = text.parse()?;
            let preview = state.preview(&self.present()?, self.desktop.log_size().as_ref())?;
            *self.loading.borrow_mut() = Some(Loading { state, preview });
        }
        Ok(None)
    }

    fn present(&self) -> Result<Snapshot, String> {
        let state = Snapshot::of(self.profiles.file_in_use(), Some(self.settings()), self.desktop.now());
        state.map_err(|error| error.to_string())
    }

    fn save_state(&self) -> Result<Option<&'static str>, String> {
        self.profiles.list().map_err(|error| error.to_string())?; // nobody could load a file with a mistake in the rules
        let state = self.present()?;
        let is_saved = self.desktop.save(&format!("Doorman {}.txt", state.saved.day), &state.to_string())?;
        Ok(is_saved.then_some(SAVED))
    }

    /// The firewall reads a file, and makes the changes that are for the whole Mac.
    fn load(&self, state: Snapshot) -> Result<Option<&'static str>, String> {
        let error = |error: std::io::Error| error.to_string();
        let folder = self.desktop.folder();
        let file = folder.join("state.txt");
        fs::create_dir_all(&folder).and_then(|()| fs::write(&file, state.to_string())).map_err(error)?;
        let is_loaded = self.ask(&words(&[&"import", &file.display()]));
        let _ = fs::remove_file(file);
        if !is_loaded? {
            return Ok(None);
        }
        state.settings.map_or(Ok(()), |settings| settings.save(&folder)).map_err(error)?;
        Ok(Some("Doorman is set up like that now. You can go back below."))
    }

    /// Before the settings go back to those of the first day. For the rest, the firewall does this.
    pub(super) fn keep_state(&self) -> Result<(), String> {
        let saved = Snapshots::of_user(&self.desktop.folder()).add(&self.present()?);
        saved.map(drop).map_err(|error| error.to_string())
    }

    /// Those that Doorman has saved by itself, the latest first.
    fn saved_states(&self) -> Vec<(Moment, PathBuf)> {
        let of_mac = Snapshots::of_mac(self.profiles.file_in_use()).list();
        let mut states = [of_mac, Snapshots::of_user(&self.desktop.folder()).list()].concat();
        states.sort_by(|(one, _), (other, _)| other.cmp(one));
        states.truncate(SHOWN);
        states
    }

    /// The answer is to a click there.
    pub(super) fn state_section(&self, answer: &Html) -> Html {
        let (states, now) = (self.saved_states(), self.desktop.now());
        html! {
            h2.section { "Save and load" }
            (answer)
            p { (for_this_system("Save your rules, profiles, lists and settings to a file, such as for another Mac.")) " " (PRIVATE) }
            div.buttons {
                a.button href="?settings&state=save" { "Save to a file…" }
                a.button href="?settings&state=file" { "Load from a file…" }
            }
            @if !states.is_empty() {
                p { "Before Doorman loads a file or resets something, it saves what was there:" }
                ul {
                    @for (time, file) in &states {
                        @let time = time.with_date(now);
                        @let name = file.file_stem().unwrap_or_default().to_string_lossy();
                        li {
                            span.app { strong { "Until " (time) } }
                            a.quiet aria-label={ "Go back to the state until " (time) } href={ "?settings&state=" (name) } { "Go back…" }
                        }
                    }
                }
            }
        }
    }

    /// Comes before macOS asks for the approval. Nothing if nobody wants to load a state.
    pub(super) fn loading_dialog(&self) -> Html {
        let loading = self.loading.borrow();
        html! {
            @if let Some(Loading { state, preview: Preview { changes, notes } }) = &*loading {
                div.dialog role="alertdialog" aria-modal="true" aria-labelledby="loading" aria-describedby="loading-text" {
                    div {
                        h2 id="loading" { "Load the state from " (state.saved.with_date(self.desktop.now())) "?" }
                        p id="loading-text" {
                            "It takes the place of all your rules, profiles, lists and settings. Doorman saves what is there now, so you can go back."
                        }
                        p { "This changes:" }
                        div.changes {
                            ol { @for change in changes { li { (change) } } }
                            @for note in notes { p { (note) } }
                        }
                        div.buttons {
                            a.button href="?settings&state=load" { "Load…" }
                            a.button.cancel href="?settings" autofocus { "Cancel" }
                        }
                    }
                }
            }
        }
    }
}
