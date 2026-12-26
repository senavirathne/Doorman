//! What the menu and the simple mode change with a click.

use std::collections::BTreeSet;
use std::io;

use super::overview::{own_speeds, places};
use super::speed::{for_streaming, speed_of};
use super::{Desktop, EVERYTHING, Listed, Pages, Query, example, state, words};
use crate::{Action, App, Destination, Host, MenuData, ProfileName, Purpose, Rule, Rules, Site, Speed};

type Command = Vec<String>;

impl<D: Desktop> Pages<D> {
    /// Does what someone has clicked or chosen, if the address says so.
    pub(super) fn change_at_once(&self, query: &Query) -> Result<(), String> {
        self.quit_or_start(query)?;
        query.text("menu-data").map_or(Ok(()), |data| self.change_setting("menu-data", data))?;
        self.request_all(&self.commands(query)?)
    }

    fn commands(&self, query: &Query) -> Result<Vec<Command>, String> {
        let error = |error: io::Error| error.to_string();
        let (app, to) = (query.get::<App>("app"), query.get::<Destination>("to"));
        Ok(if let Some(rule) = query.get::<Rule>("rule") {
            vec![rule.words()]
        } else if let Some(limit) = query.text("slow") {
            shell_words::split(limit).into_iter().collect()
        } else if let (Some(app), Some(to), Some(number)) = (&app, &to, query.text("speed")) {
            let speed = speed_of(number, self.settings().speed_unit)?;
            vec![[words(&[&"slow", app, to, &"to"]), split(&speed.to_string())].concat()]
        } else if query.text("use") == Some("") {
            vec![words(&[&"off"])]
        } else if let Some(name) = query.get::<ProfileName>("use") {
            vec![words(&[&"profile", &name])]
        } else if let (Some(app), Some(wanted)) = (&app, query.get::<Action>("set")) {
            let profile = self.profiles.current().map_err(error)?;
            match query.text("site").and_then(|host| host.parse().ok()) {
                Some(host) => self.switch_site(&self.rules(&profile).map_err(error)?, app, &Site::of(&host), wanted),
                None => {
                    let to = to.as_ref().unwrap_or(&EVERYTHING);
                    self.setting(&profile, app, to, Some(wanted))?.into_iter().collect()
                }
            }
        } else if let Some(quality) = query.text("quality") {
            let speed = match quality {
                "never" => None,
                _ => Some(quality.parse::<Speed>().map_err(|_| "Choose a quality.")?),
            };
            let rules = self.profiles.current().and_then(|profile| self.rules(&profile)).map_err(error)?;
            let streaming = self.streaming_sites().list().map_err(error)?;
            // Those for single sites would come first.
            let own = own_speeds(&rules, &streaming);
            let own = own.map(|limit| words(&[&"slow", &limit.app, &limit.destination, &"never"]));
            own.chain([for_streaming(speed)]).collect()
        } else if query.has("limit") {
            Vec::new() // someone still chooses
        } else if let (Some(amount), Some(time)) = (query.text("amount"), query.text("time")) {
            let profile = self.profiles.current().map_err(error)?;
            let limit = if amount == "none" { amount.to_string() } else { format!("{amount} {time}") };
            vec![[words(&[&"limit", &profile]), split(&limit)].concat()]
        } else if let Some(change) = query.text("undo") {
            vec![["undo"].into_iter().chain(change.split(' ')).map(str::to_string).collect()]
        } else if let Some(ads) = query.text("ads") {
            vec![words(&[&if ads == "off" { "remove-blocklist" } else { "add-blocklist" }, &Purpose::Ads])]
        } else {
            Vec::new()
        })
    }

    /// Switches a site on or off for an app, whatever the rules say about its hosts so far.
    fn switch_site(&self, rules: &Rules, app: &App, site: &Site, wanted: Action) -> Vec<Command> {
        let is_part = |host: &Host| matches!(host, Host::Name(host) if Site::of(host) == *site);
        let activity = self.desktop.activity().unwrap_or_default();
        let App::At(path) = app else { return Vec::new() };
        let hosts = MenuData::ALL.into_iter().flat_map(|time| places(&activity, path, time)).map(|place| place.to);
        let hosts: BTreeSet<Destination> = hosts.filter(|to| is_part(&to.host)).collect();
        let whole = Destination { host: Host::Site(site.clone()), port: None };
        let listed = self.listed(hosts.iter().chain([&whole]).map(|to| (app, to)));

        let mut rules = rules.clone();
        let mut commands = Vec::new();
        let is_about_site = |rule: &Rule| {
            let host = example(app, &rule.destination).and_then(|connection| connection.host);
            host.is_some_and(|host| Site::of(&host) == *site)
        };
        let is_contrary = |rule: &&Rule| rule.app == *app && rule.action != wanted && is_about_site(rule);
        for Rule { destination, .. } in rules.clone().iter().filter(is_contrary) {
            rules.remove(app, destination);
            commands.push(words(&[&"remove", app, destination]));
        }
        let differs = |rules: &Rules, listed: &Listed, to| state(rules, listed, app, to) != Some(wanted);
        let mut add = |rules: &mut Rules, to: &Destination| {
            rules.add(Rule { action: wanted, app: app.clone(), destination: to.clone(), until: None });
            commands.push(words(&[&wanted, app, to]));
        };
        if hosts.iter().chain([&whole]).any(|to| differs(&rules, &listed, to)) {
            add(&mut rules, &whole);
        }
        for host in &hosts {
            if differs(&rules, &listed, host) {
                add(&mut rules, host); // a rule for every app names it
            }
        }
        commands
    }
}

fn split(text: &str) -> Command {
    text.split(' ').map(str::to_string).collect()
}
