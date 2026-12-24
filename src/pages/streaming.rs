//! The page with the streaming sites: where their videos come from, and how fast these may be.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, speed};
use crate::{
    Activity, HeavyAddress, Host, MenuData, Mode, PlaceUse, SiteName, StreamingAddress, StreamingSites,
    heavy_addresses, size, typed_address,
};

const SUGGESTIONS: usize = 5;

impl<D: Desktop> Pages<D> {
    pub(super) fn streaming_sites(&self) -> StreamingSites {
        StreamingSites::new(self.profiles.file_in_use())
    }

    /// Those that have used the most in this time: streaming sites that are missing on the list, or everything else.
    pub(super) fn heavy_addresses(
        &self,
        activity: &Activity,
        time: MenuData,
        is_streaming: bool,
    ) -> io::Result<Vec<HeavyAddress>> {
        let used = activity.places.iter().filter_map(|PlaceUse { host, data }| match host {
            Host::Name(host) => Some((host.clone(), time.of(data))),
            _ => None,
        });
        let addresses = heavy_addresses(&self.streaming_sites().list()?, used).into_iter();
        Ok(addresses.filter(|address| address.is_streaming == is_streaming).take(SUGGESTIONS).collect())
    }

    /// Without a change to make, this does nothing.
    pub(super) fn change_streaming_sites(&self, query: &Query) -> Result<(), String> {
        if query.has("speed") {
            let profile = self.profiles.current().map_err(|error| error.to_string())?;
            let speed = match query.text("custom").filter(|number| !number.trim().is_empty()) {
                None if query.text("speed") == Some("never") => None,
                custom => Some(speed::chosen_speed(custom, query.get("speed"), self.settings().speed_unit)?),
            };
            return self.change_rules(&profile, speed::for_streaming(speed));
        }
        if query.has("reset") {
            return self.change_profiles("go back to its own list of streaming sites", &[&"reset-streaming-sites"]);
        }
        let address = |key| {
            let mistake = |text| format!("“{text}” isn’t an address such as *.example.com.");
            query.text(key).map(|text| typed_address(text).map_err(|_| mistake(text))).transpose()
        };
        let Some(site) = query.text("site") else { return Ok(()) };
        let site: SiteName = site.parse().map_err(|_| "Say which site it belongs to.")?;
        if let Some(host) = address("add")? {
            let purpose = format!("slow down the videos of {site} from {host}");
            return self.change_profiles(&purpose, &[&"add-streaming-site", &site, &host]);
        }
        if let Some(host) = address("delete")? {
            let purpose = format!("delete the address {host} of {site}");
            return self.change_profiles(&purpose, &[&"delete-streaming-site", &site, &host]);
        }
        let host = address("address")?;
        let from = host.as_ref().map_or(String::new(), |host| format!(" from {host}"));
        let (purpose, verb) = match query.text("set") {
            Some("on") => ("slow down", "add-streaming-site"),
            Some("off") => ("no longer slow down", "remove-streaming-site"),
            _ => return Ok(()),
        };
        let purpose = format!("{purpose} the videos of {site}{from}");
        match host {
            Some(host) => self.change_profiles(&purpose, &[&verb, &site, &host]),
            None => self.change_profiles(&purpose, &[&verb, &site]),
        }
    }

    /// Someone who has just switched an address sees the others of the same site too.
    pub(super) fn streaming_page(&self, query: &Query, problem: Option<String>) -> io::Result<Html> {
        let switched = query.text("site").filter(|_| query.has("address"));
        let profile = self.profiles.current()?;
        let speed = self.rules(&profile)?.streaming_speed();
        let list = self.streaming_sites().list()?;
        let sites: Vec<&[StreamingAddress]> = list.chunk_by(|address, next| address.site == next.site).collect();
        let suggested = self.heavy_addresses(&self.desktop.activity().unwrap_or_default(), MenuData::Month, true)?;
        let has_changes = list.iter().any(|address| address.is_added || !address.is_on);
        Ok(html! {
            (navigation(&self.profiles.list()?, &Page::Streaming))
            main {
                h1 { "Streaming sites" }
                @if let Some(problem) = &problem { (problem_note(problem)) }
                p { "These sites choose the quality of a video by the speed they get. Slow them down, and they use less data, while their pages stay fast. This is also the video quality in the simple mode." }
                h2.section { "Speed in the profile " (profile) }
                form.settings {
                    input type="hidden" name="streaming" value="";
                    (speed::choices(Some("No limit"), speed, self.settings().speed_unit))
                    button.button { "Save this speed" }
                }
                h2.section { "Add an address" }
                @if !suggested.is_empty() {
                    p { "These look like streaming sites too, and use a lot of data." }
                    ul {
                        @for HeavyAddress { site, host, bytes, .. } in &suggested {
                            li {
                                span.app { strong { (host) } small { (site) ", " (size(*bytes)) " this month" } }
                                a.quiet aria-label={ "Add " (host) } href=(link(site, &[("add", &host.to_string())])) { "Add" }
                            }
                        }
                    }
                }
                p { "For another one, play a video and look under Connections for the host with the most data." }
                form.settings {
                    input type="hidden" name="streaming" value="";
                    input type="text" name="add" required placeholder="*.example.com, or https://…" aria-label="Another address";
                    input type="text" name="site" required maxlength="64" list="sites" placeholder="YouTube, or a new name" aria-label="Its site";
                    datalist id="sites" { @for addresses in &sites { option value=(addresses[0].site) {} } }
                    button.button { "Add this address" }
                }
                h2.section { "Sites" }
                ul { @for addresses in &sites { (entry(addresses, switched == Some(addresses[0].site.to_string().as_str()))) } }
                @if has_changes { div.buttons { a.quiet href="?streaming&reset" { "Back to Doorman’s own list" } } }
                (mode_switch(Mode::Advanced, false))
            }
        })
    }
}

/// A site, which opens to show where its videos come from.
fn entry(addresses: &[StreamingAddress], is_open: bool) -> Html {
    let site = &addresses[0].site;
    let on = addresses.iter().filter(|address| address.is_on).count();
    html! {
        li {
            (switch(&site.to_string(), site, None, on > 0))
            span.app { strong { (site) } }
            details open[is_open] {
                summary aria-label={ "Addresses of " (site) } {
                    @if on > 0 && on < addresses.len() { (on) " of " }
                    (addresses.len()) @if addresses.len() == 1 { " address" } @else { " addresses" }
                }
                ul {
                    @for StreamingAddress { host, is_on, is_added, .. } in addresses {
                        @let address = host.to_string();
                        li {
                            (switch(&address, site, Some(&address), *is_on))
                            span.app { (address) }
                            @if *is_added {
                                a.quiet aria-label={ "Delete " (address) } href=(link(site, &[("delete", &address)])) { "Delete" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// For one address, or for the whole site.
fn switch(label: &str, site: &SiteName, address: Option<&str>, is_on: bool) -> Html {
    let set = ("set", if is_on { "off" } else { "on" });
    let change: Vec<(&str, &str)> = [set].into_iter().chain(address.map(|address| ("address", address))).collect();
    html! { a.switch role="checkbox" aria-checked=(is_on) aria-label=(label) href=(link(site, &change)) {} }
}

fn link(site: &SiteName, change: &[(&str, &str)]) -> String {
    let query = Serializer::new(String::new()).append_pair("site", &site.to_string()).extend_pairs(change).finish();
    format!("?streaming&{query}")
}
