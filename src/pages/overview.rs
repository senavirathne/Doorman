//! What the menu and the simple mode show: the apps that use data or connect, each with its sites.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;

use maud::{Html, html};

use super::{Desktop, EVERYTHING, Listed, Pages, percent};
use crate::{
    Action, Activity, App, AppPath, Destination, Host, LimitUse, MenuData, Moment, Profile, Rules, Settings, Site, size,
};

/// The latest of an app's sites, and as many addresses without a name. The log has the others.
const SITES_SHOWN: usize = 12;

/// Everything as it is at the same moment.
pub(super) struct Overview<'a> {
    pub(super) profiles: &'a [Profile],
    pub(super) rules: &'a Rules,
    pub(super) listed: &'a Listed,
    pub(super) settings: Settings,
    pub(super) now: Moment,
    pub(super) is_off: bool,
    pub(super) limit: Option<LimitUse>,
    /// All apps together, in the time that the user has chosen.
    pub(super) bytes: u64,
    pub(super) speed: u64,
    pub(super) apps: Vec<Entry<'a>>,
    pub(super) macos: Vec<Entry<'a>>,
}

pub(super) struct Entry<'a> {
    pub(super) app: AppPath,
    pub(super) bytes: u64,
    pub(super) speed: u64,
    /// Without ports, the latest first.
    pub(super) places: Vec<&'a Destination>,
}

impl<D: Desktop> Pages<D> {
    pub(super) fn overview(&self, show: impl FnOnce(&Overview) -> Html) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let rules = self.rules(&self.profiles.current()?)?;
        let activity = self.desktop.activity();
        let is_off = activity.is_none();
        let activity = activity.unwrap_or_default();
        let places: Vec<Destination> = activity.recent.iter().map(|recent| place(&recent.rule.destination)).collect();
        let settings = self.settings();
        let data = settings.menu_data;
        let entries = entries(&rules, &activity, &places, data);
        let apps: Vec<App> = entries.iter().map(|entry| App::At(entry.app.clone())).collect();
        let pairs = entries
            .iter()
            .zip(&apps)
            .flat_map(|(entry, app)| entry.places.iter().copied().chain([&EVERYTHING]).map(move |to| (app, to)));
        let listed = self.listed(pairs);
        let (macos, apps) = entries.into_iter().partition(|entry| entry.app.is_part_of_macos());
        Ok(show(&Overview {
            profiles: &profiles,
            rules: &rules,
            listed: &listed,
            settings,
            now: self.desktop.now(),
            is_off,
            limit: activity.limit,
            bytes: activity.data.iter().map(|app| data.of(app)).sum(),
            speed: activity.data.iter().map(|app| app.last_second).sum(),
            apps,
            macos,
        }))
    }
}

/// Ports would only make the lists longer.
pub(super) fn place(to: &Destination) -> Destination {
    Destination { host: to.host.clone(), port: None }
}

/// The app that has used the most comes first. One that someone has switched off stays, to switch it on again.
fn entries<'a>(rules: &Rules, activity: &Activity, places: &'a [Destination], time: MenuData) -> Vec<Entry<'a>> {
    let mut entries = BTreeMap::<AppPath, Entry>::new();
    let new = |app: &AppPath| Entry { app: app.clone(), bytes: 0, speed: 0, places: Vec::new() };
    for data in activity.data.iter().filter(|data| time.of(data) > 0) {
        let entry = entries.entry(data.app.clone()).or_insert_with(|| new(&data.app));
        (entry.bytes, entry.speed) = (time.of(data), data.last_second);
    }
    for (recent, place) in activity.recent.iter().zip(places) {
        let App::At(app) = &recent.rule.app else { continue };
        let entry = entries.entry(app.clone()).or_insert_with(|| new(app));
        if !entry.places.contains(&place) {
            entry.places.push(place);
        }
    }
    for rule in rules.iter().filter(|rule| rule.action == Action::Block && rule.destination == EVERYTHING) {
        if let App::At(app) = &rule.app {
            entries.entry(app.clone()).or_insert_with(|| new(app));
        }
    }
    let mut entries: Vec<Entry> = entries.into_values().collect();
    entries.sort_by_key(|entry| Reverse(entry.bytes));
    entries
}

/// How much of the limit is used.
pub(super) fn usage(usage: &LimitUse, now: Moment) -> Html {
    let LimitUse { used, limit } = usage;
    let is_reached = used >= &limit.bytes;
    html! {
        div.limit {
            span.bar.reached[is_reached] { i style={ "width:" (percent(*used, limit.bytes).min(100)) "%" } {} }
            small {
                @if is_reached {
                    "The limit of " (size(limit.bytes)) " is reached, so apps can’t connect until " (limit.next(now)) "."
                } @else {
                    (size(*used)) " of " (size(limit.bytes)) " " (limit.span(now))
                    @if let Some(end) = limit.until { ", until " (end.brief(now)) }
                }
            }
        }
    }
}

/// Puts the hosts of a site together, the latest first. Addresses without a name come on their own.
pub(super) fn by_site<'a>(places: &[&'a Destination]) -> (Vec<(Site, Vec<&'a Destination>)>, Vec<&'a Destination>) {
    let (mut sites, mut addresses) = (Vec::<(Site, Vec<_>)>::new(), Vec::new());
    for &place in places {
        let Host::Name(host) = &place.host else {
            addresses.push(place);
            continue;
        };
        let site = Site::of(host);
        match sites.iter().position(|(other, _)| *other == site) {
            Some(index) => sites[index].1.push(place),
            None if sites.len() < SITES_SHOWN => sites.push((site, vec![place])),
            None => {}
        }
    }
    addresses.truncate(SITES_SHOWN);
    (sites, addresses)
}
