//! The page that makes a new profile: its name, its kind, and the internet connection that it is for.

use std::io;

use maud::{Html, html};

use super::{Desktop, KINDS, Page, Pages, Query, explanation, mode_switch, navigation, problem_note, title, words};
use crate::{Kind, Mode, Network, PC, Profile, ProfileName, Router, for_this_system};

impl<D: Desktop> Pages<D> {
    /// After a mistake, it still has what someone has chosen.
    pub(super) fn new_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let chosen = query.get("kind").unwrap_or(Kind::AllowList);
        Ok(html! {
            (navigation(&profiles, &Page::New))
            main {
                h1 { "New profile" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                form {
                    label for="name" { "Name" }
                    input id="name" name="add" type="text" required maxlength="64" placeholder="Travel" autofocus value=[query.text("add")];
                    @for kind in KINDS {
                        label.kind {
                            input type="radio" name="kind" value=(kind) checked[kind == chosen];
                            span { strong { (title(kind)) } small { (explanation(kind)) } }
                        }
                    }
                    (self.connections_to_choose(&profiles, query))
                    button.button { "Add profile" }
                }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }

    /// Any, the network that this Mac is on now, and those that other profiles have.
    fn connections_to_choose(&self, profiles: &[Profile], query: &Query) -> Html {
        let here = self.desktop.routers().first().copied();
        let chosen = query.get::<Router>("router");
        let choice = |router: Option<Router>, name: &str, explanation: &str| {
            let value = router.map(|router| router.to_string()).unwrap_or_default();
            html! {
                label.kind {
                    input type="radio" name="router" value=(value) checked[router == chosen];
                    span { strong { (name) } small { (explanation) } }
                }
            }
        };
        let is_known = here.is_some_and(|here| known(profiles).any(|(_, network)| network.router == here));
        html! {
            h2 { "Internet connection" }
            (choice(None, "Any internet connection", "You choose when to use the profile, or you give it times in the schedule."))
            @if let Some(here) = here.filter(|_| !is_known) {
                (choice(Some(here), "This internet connection", &for_this_system("Doorman switches to the profile at once, and whenever this Mac is on this network.")))
                input.its-name type="text" name="network" maxlength="64" placeholder="Its name, such as Home"
                    aria-label="Name of this internet connection" value=[query.text("network")];
            }
            @for (profile, Network { router, name }) in known(profiles) {
                @let explanation = if here == Some(*router) {
                    format!("This {PC} is on this network now. Doorman switches to the profile at once, instead of {profile}.")
                } else {
                    format!("Doorman switches to the profile there, instead of {profile}.")
                };
                (choice(Some(*router), name, &explanation))
            }
        }
    }

    /// Someone approves the profile and its connection at once.
    pub(super) fn add_profile(&self, query: &Query) -> Result<ProfileName, String> {
        let name = query.text("add").unwrap_or_default();
        let name: ProfileName = name.parse().map_err(|_| format!("“{name}” can’t be the name of a profile."))?;
        let kind: Kind = query.get("kind").ok_or("Choose what kind of profile it is.")?;
        let mut commands = vec![words(&[&"add-profile", &name, &kind])];
        if let Some(router) = query.get::<Router>("router") {
            let profiles = self.profiles.list().map_err(|error| error.to_string())?;
            let before = known(&profiles).find(|(_, network)| network.router == router);
            let typed = query.text("network").map(str::trim).filter(|name| !name.is_empty());
            let network = before.map(|(_, network)| network.name.as_str()).or(typed);
            let network = network.ok_or("This internet connection needs a name, such as Home.")?;
            commands.push(words(&[&"add-network", &name, &network, &router]));
        }
        self.request_all(&commands)?;
        Ok(name)
    }
}

/// The networks that have a name already, each with its profile.
fn known(profiles: &[Profile]) -> impl Iterator<Item = (&ProfileName, &Network)> {
    profiles.iter().flat_map(|profile| profile.networks.iter().map(move |network| (&profile.name, network)))
}
