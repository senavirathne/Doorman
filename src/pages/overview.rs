//! What the menu and the simple mode show: the apps that use data or connect, each with its sites.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::answer::{Answer, Asked, Control, Fact, WAITING, decided};
use super::{Desktop, EVERYTHING, Listed, Off, Pages, in_use, percent, state};
use crate::data_use::CALLS;
use crate::{
    Action, Activity, App, AppPath, Choice, DataUse, Destination, Host, LimitUse, MenuData, Moment, PlaceUse, Profile,
    Protection, RecentConnection, Rules, Settings, Site, Speed, SpeedLimit, SpeedUnit, StreamingAddress, Timetable,
    size,
};

/// Of an app, those that use data.
const BUSY_SITES_SHOWN: usize = 15;
/// The latest others, such as blocked ones. The log has the rest.
const QUIET_SITES_SHOWN: usize = 10;
/// Of a site. A video can come from dozens.
pub(super) const HOSTS_SHOWN: usize = 10;
/// A megabit a second, which is a gigabyte in two hours.
const HIGH_SPEED: u64 = 125_000;

/// Everything as it is at the same moment.
pub(super) struct Overview<'a> {
    pub(super) profiles: &'a [Profile],
    pub(super) timetable: &'a Timetable,
    pub(super) rules: &'a Rules,
    /// How fast the videos of all streaming sites may be, or as fast as they can. An error if they differ.
    pub(super) video_speed: Result<Option<Speed>, Different>,
    pub(super) listed: &'a Listed,
    pub(super) settings: Settings,
    pub(super) now: Moment,
    /// Why nothing applies now.
    pub(super) off: Option<Off>,
    pub(super) protection: Protection,
    pub(super) icon_note: Html,
    pub(super) limits: Vec<LimitUse>,
    /// All apps together, in the time that the user has chosen.
    pub(super) bytes: u64,
    pub(super) speed: u64,
    pub(super) apps: Vec<Entry>,
    pub(super) macos: Vec<Entry>,
    /// The last change that someone wanted, as long as that is new.
    pub(super) asked: Option<Asked>,
}

pub(super) struct Entry {
    pub(super) app: AppPath,
    pub(super) bytes: u64,
    pub(super) speed: u64,
    /// The one with the most data comes first.
    pub(super) sites: Vec<SiteEntry>,
    /// Those without a name.
    pub(super) addresses: Vec<PlaceEntry>,
    /// All of its calls, games and everything else over UDP.
    pub(super) calls: Option<PlaceEntry>,
    /// Whether it keeps trying to connect somewhere, and Doorman keeps blocking it.
    pub(super) is_trying: bool,
}

pub(super) struct SiteEntry {
    pub(super) site: Site,
    /// The one with the most data comes first.
    pub(super) hosts: Vec<PlaceEntry>,
}

/// Where an app has connected to, without the port, which would only make the lists longer.
#[derive(Clone)]
pub(super) struct PlaceEntry {
    pub(super) to: Destination,
    pub(super) bytes: u64,
    pub(super) speed: u64,
    /// Whether the app keeps trying to connect there, and Doorman keeps blocking it.
    pub(super) is_trying: bool,
    /// Whether the latest connections have one that Doorman has blocked.
    pub(super) was_blocked: bool,
}

impl Overview<'_> {
    /// Until when the profile in use is there, or Doorman is off, if someone has scheduled that.
    pub(super) fn until(&self) -> Option<String> {
        let planned = self.timetable.at(self.now)?;
        let until = self.timetable.next_change(self.now).filter(|_| *planned == in_use(self.profiles))?;
        Some(format!("until {}", until.brief_end(self.now)))
    }

    /// What has become of the last click, if that was on this place.
    pub(super) fn answer_about(&self, app: &App, to: &Destination, who: &str) -> Option<Html> {
        let state = decided(state(self.rules, self.listed, app, to));
        let verb = if to.host == Host::Calls { "are" } else { "is" };
        self.asked.as_ref()?.note(&Control::Place(app.clone(), to.clone()), Fact { who, verb, state })
    }

    pub(super) fn answer_about_profile(&self) -> Option<Html> {
        let (who, state) = match in_use(self.profiles) {
            Choice::Profile(name) => (name.to_string(), "in use"),
            Choice::Off => ("Doorman".to_string(), "off"),
        };
        self.asked.as_ref()?.note(&Control::Profile, Fact { who: &who, verb: "is", state })
    }

    /// About a click on something that has no place of its own for it, such as a button that takes a change back.
    pub(super) fn other_answer(&self) -> Html {
        let text = match self.asked.as_ref().filter(|asked| asked.about == Control::Other) {
            Some(Asked { answer: Answer::Waiting, .. }) => WAITING,
            Some(Asked { answer: Answer::Cancelled(_), .. }) => "Cancelled. Nothing has changed.",
            _ => return html! {},
        };
        html! { p.state { small class="answer" data-said=(text) { (text) } } }
    }

    /// Then nobody knows how much data apps use, and nothing can change.
    pub(super) fn is_stopped(&self) -> bool {
        self.off == Some(Off::NoFirewall)
    }
}

impl Entry {
    /// Of what makes most of a high speed, such as `7.7 Mbit/s · YouTube`. If nothing does, the speed on its own.
    pub(super) fn high_speed(&self, unit: SpeedUnit) -> Option<String> {
        let speed = unit.text(self.speed).filter(|_| is_high(self.speed))?;
        let sites = self.sites.iter().map(|site| (site.speed(), site.site.name.clone()));
        let addresses = self.addresses.iter().map(|place| (place.speed, place.to.to_string()));
        let calls = self.calls.iter().map(|calls| (calls.speed, CALLS.to_string()));
        let all = sites.chain(addresses).chain(calls);
        let busiest = all.max_by_key(|(speed, _)| *speed).filter(|(busy, _)| busy * 2 >= self.speed);
        Some(busiest.map_or(speed, |(speed, name)| format!("{} · {name}", unit.text_or_zero(speed))))
    }
}

impl SiteEntry {
    pub(super) fn destinations(&self) -> Vec<Destination> {
        self.hosts.iter().map(|place| place.to.clone()).collect()
    }

    pub(super) fn bytes(&self) -> u64 {
        self.hosts.iter().map(|host| host.bytes).sum()
    }

    pub(super) fn speed(&self) -> u64 {
        self.hosts.iter().map(|host| host.speed).sum()
    }

    pub(super) fn is_trying(&self) -> bool {
        self.hosts.iter().any(|host| host.is_trying)
    }
}

/// These streaming sites have speed limits of their own.
pub(super) struct Different(pub(super) Vec<String>);

fn video_speed(rules: &Rules, streaming: &[StreamingAddress]) -> Result<Option<Speed>, Different> {
    let own: Vec<(&SpeedLimit, String)> = own_speeds(rules, streaming).collect();
    match (own.first(), rules.streaming_speed()) {
        (None, speed) => Ok(speed),
        // Doorman 0.3 had a line for each of the hosts that it knew.
        (Some((first, _)), None) if own.len() == 8 && own.iter().all(|(limit, _)| limit.speed == first.speed) => {
            Ok(Some(first.speed))
        }
        _ => Err(Different(own.into_iter().map(|(_, site)| site).collect::<BTreeSet<_>>().into_iter().collect())),
    }
}

/// The speed limits for single streaming sites, in every app, and whose they are. They come before the one for all of them.
pub(super) fn own_speeds<'a>(
    rules: &'a Rules,
    streaming: &'a [StreamingAddress],
) -> impl Iterator<Item = (&'a SpeedLimit, String)> {
    rules.speed_limits().filter(|limit| limit.app == App::Any).filter_map(|limit| {
        let host = &limit.destination.host;
        let is_part = |address: &Host| address == host || matches!(host, Host::Name(name) if address.has(name));
        Some((limit, streaming.iter().find(|address| is_part(&address.host))?.site.to_string()))
    })
}

/// Worth pointing out.
pub(super) fn is_high(speed: u64) -> bool {
    speed >= HIGH_SPEED
}

impl<D: Desktop> Pages<D> {
    pub(super) fn overview(&self, show: impl FnOnce(&Overview) -> Html) -> io::Result<Html> {
        let profiles = self.profiles.list()?;
        let timetable = self.timetable(&profiles)?;
        let rules = self.rules(&self.profiles.current()?)?;
        let activity = self.desktop.activity();
        let has_profile = profiles.iter().any(|profile| profile.is_in_use);
        let off = match activity {
            None => Some(Off::NoFirewall),
            Some(_) if !has_profile => Some(Off::NoProfile),
            Some(_) => None,
        };
        let activity = activity.unwrap_or_default();
        let settings = self.settings();
        let data = settings.menu_data;
        let entries = if off.is_none() { entries(&rules, &activity, data) } else { Vec::new() };
        let apps: Vec<App> = entries.iter().map(|entry| App::At(entry.app.clone())).collect();
        let places = |entry: &'_ Entry| -> Vec<Destination> {
            let hosts = entry.sites.iter().flat_map(|site| &site.hosts).chain(&entry.addresses);
            hosts.map(|place| place.to.clone()).chain([EVERYTHING, Destination::CALLS]).collect()
        };
        let places: Vec<Vec<Destination>> = entries.iter().map(places).collect();
        let listed =
            self.listed(apps.iter().zip(&places).flat_map(|(app, places)| places.iter().map(move |to| (app, to))));
        let streaming = self.streaming_sites().list().unwrap_or_default();
        let (macos, apps) = entries.into_iter().partition(|entry| entry.app.is_part_of_system());
        Ok(show(&Overview {
            profiles: &profiles,
            timetable: &timetable,
            rules: &rules,
            video_speed: video_speed(&rules, &streaming),
            listed: &listed,
            settings,
            now: self.desktop.now(),
            off,
            protection: activity.protection.clone(),
            icon_note: self.icon_note(),
            limits: if has_profile { activity.limits.clone() } else { Vec::new() },
            bytes: activity.data.iter().map(|app| data.of(app)).sum(),
            speed: activity.data.iter().map(|app| app.speed).sum(),
            apps,
            macos,
            asked: self.asked(),
        }))
    }
}

/// The app that has used the most comes first. One that someone has switched off stays, to switch it on again.
fn entries(rules: &Rules, activity: &Activity, time: MenuData) -> Vec<Entry> {
    let mut apps = BTreeMap::<AppPath, (u64, u64)>::new();
    for data in activity.data.iter().filter(|data| time.of(data) > 0) {
        apps.insert(data.app.clone(), (time.of(data), data.speed));
    }
    let recent = activity.recent.iter().map(|recent| &recent.rule.app);
    let switched_off = rules.iter().filter(|rule| rule.action == Action::Block && rule.destination == EVERYTHING);
    for app in recent.chain(switched_off.map(|rule| &rule.app)) {
        if let App::At(app) = app {
            apps.entry(app.clone()).or_default();
        }
    }
    let entry = |(app, (bytes, speed)): (AppPath, (u64, u64))| {
        let (sites, addresses) = by_site(places(activity, &app, time));
        let calls = calls(rules, activity, &app, time);
        let is_trying = recent_of(activity, &app).any(RecentConnection::is_trying);
        Entry { app, bytes, speed, sites, addresses, calls, is_trying }
    };
    let mut entries: Vec<Entry> = apps.into_iter().map(entry).collect();
    entries.sort_by_key(|entry| Reverse(entry.bytes));
    entries
}

/// Where the app has used data in this time, the most first, and then where else it has connected to, the latest first.
pub(super) fn places(activity: &Activity, app: &AppPath, time: MenuData) -> Vec<PlaceEntry> {
    let of_app = activity.places.iter().filter(|place| place.data.app == *app);
    let place = |host: &Host, bytes, speed| {
        let is_there = |recent: &RecentConnection| recent.rule.destination.host == *host;
        let is_trying = recent_of(activity, app).any(|recent| is_there(recent) && recent.is_trying());
        let was_blocked =
            recent_of(activity, app).any(|recent| is_there(recent) && recent.rule.action == Action::Block);
        PlaceEntry { to: Destination { host: host.clone(), port: None }, bytes, speed, is_trying, was_blocked }
    };
    let has_host = |PlaceUse { host, data }: &PlaceUse| Some(place(host.as_ref()?, time.of(data), data.speed));
    let mut places: Vec<PlaceEntry> = of_app.filter_map(has_host).collect();
    places.retain(|place| place.bytes > 0 || place.speed > 0);
    places.sort_by_key(|place| Reverse(place.bytes));
    for recent in recent_of(activity, app) {
        let host = &recent.rule.destination.host;
        if *host != Host::Calls && !places.iter().any(|place| place.to.host == *host) {
            places.push(place(host, 0, 0));
        }
    }
    places
}

/// None if nobody knows of any, and no rule is about them.
pub(super) fn calls(rules: &Rules, activity: &Activity, app: &AppPath, time: MenuData) -> Option<PlaceEntry> {
    let is_theirs = |place: &&PlaceUse| place.data.app == *app && place.host.is_none();
    let data: Option<&DataUse> = activity.places.iter().find(is_theirs).map(|place| &place.data);
    let mut recent = recent_of(activity, app).filter(|recent| recent.rule.destination.host == Host::Calls);
    let is_trying = recent.clone().any(RecentConnection::is_trying);
    let has_rule = rules.find(&App::At(app.clone()), &Destination::CALLS).is_some();
    let (bytes, speed) = data.map(|data| (time.of(data), data.speed)).unwrap_or_default();
    let is_known = data.is_some() || has_rule || recent.next().is_some();
    is_known.then_some(PlaceEntry { to: Destination::CALLS, bytes, speed, is_trying, was_blocked: false })
}

fn recent_of<'a>(activity: &'a Activity, app: &AppPath) -> impl Iterator<Item = &'a RecentConnection> + Clone {
    activity.recent.iter().filter(move |recent| matches!(&recent.rule.app, App::At(other) if other == app))
}

/// Puts the hosts of a site together. Addresses without a name come on their own.
pub(super) fn by_site(places: Vec<PlaceEntry>) -> (Vec<SiteEntry>, Vec<PlaceEntry>) {
    let (mut sites, mut addresses) = (Vec::<SiteEntry>::new(), Vec::new());
    for place in places {
        let Host::Name(host) = &place.to.host else {
            addresses.push(place);
            continue;
        };
        let site = Site::of(host);
        match sites.iter_mut().find(|entry| entry.site == site) {
            Some(entry) => entry.hosts.push(place),
            None => sites.push(SiteEntry { site, hosts: vec![place] }),
        }
    }
    sites.sort_by_key(|site| Reverse(site.bytes()));
    let (mut busy, mut quiet): (Vec<_>, Vec<_>) =
        sites.into_iter().partition(|site| site.bytes() > 0 || site.speed() > 0);
    busy.truncate(BUSY_SITES_SHOWN);
    quiet.truncate(QUIET_SITES_SHOWN);
    busy.append(&mut quiet);
    addresses.truncate(QUIET_SITES_SHOWN);
    (busy, addresses)
}

/// How much of a limit is used.
pub(super) fn usage(usage: &LimitUse, now: Moment) -> Html {
    let LimitUse { part, used, limit } = usage;
    let is_reached = used >= &limit.bytes;
    let bar = html! {
        span.bar.reached[is_reached] { i style={ "width:" (percent(*used, limit.bytes).min(100)) "%" } {} }
    };
    html! {
        div.limit {
            @if is_reached {
                (bar)
                small {
                    @if part.is_everything() {
                        "The limit of " (limit.size()) " is reached, so apps can’t connect until " (limit.next(now)) "."
                    } @else {
                        (part.label()) " has reached its limit of " (limit.size()) ". Doorman blocks it until " (limit.next(now)) "."
                    }
                }
            } @else {
                p.left {
                    @if !part.is_everything() { (part.label()) ": " }
                    strong { (size(limit.bytes - used)) " left" } " of " (limit.size())
                }
                (bar)
                small { (limit.outlook(now)) }
            }
        }
    }
}

/// Marks what an app keeps trying to reach, while Doorman keeps blocking it. Only VoiceOver says so in words.
pub(super) fn blinking_dot() -> Html {
    html! { span.dot.blocked-dot.trying role="img" aria-label="Trying to connect, but blocked" {} }
}

/// An icon, with that dot at its corner if there is something to mark.
pub(super) fn marked(icon: Html, is_trying: bool) -> Html {
    html! { span.icon { (icon) @if is_trying { (blinking_dot()) } } }
}

/// A name in full, with what else there is to say about it. Without room for both, that stands below the name.
pub(super) fn named(name: &str, facts: Html) -> Html {
    html! { span.named { span.name { (name) } span.aside { (facts) } } }
}

/// A telephone, where a site has its icon.
pub(super) fn calls_icon() -> Html {
    let handset = "M5 2 2.5 3.2C2 8.7 7.3 14 12.8 13.5L14 11l-3.2-2-1.5 1.3C7.7 9.6 6.4 8.3 5.7 6.7L7 5.2z";
    html! { svg.calls viewBox="0 0 16 16" width="18" height="18" aria-hidden="true" { path d=(handset) {} } }
}

pub(super) fn icon(kind: &str, of: &str) -> String {
    format!("icon?{}", Serializer::new(String::new()).append_pair(kind, of).finish())
}
