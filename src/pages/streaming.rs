//! The page with the streaming sites: where their videos come from, and how fast these may be.

use std::io;

use form_urlencoded::Serializer;
use maud::{Html, html};

use super::{Desktop, Page, Pages, Query, mode_switch, navigation, problem_note, speed};
use crate::options::wrong_address;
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
            Some(Host::Name(host)) => Some((host.clone(), time.of(data))),
            _ => None,
        });
        let addresses = heavy_addresses(&self.streaming_sites().list()?, used).into_iter();
        Ok(addresses.filter(|address| address.is_streaming == is_streaming).take(SUGGESTIONS).collect())
    }

    /// Without a change to make, this does nothing.
    pub(super) fn change_streaming_sites(&self, query: &Query) -> Result<(), String> {
        if query.has("quality") {
            let profile = self.profiles.current().map_err(|error| error.to_string())?;
            return self.change_rules(&profile, speed::for_streaming(query.get("quality")));
        }
        if query.has("reset") {
            return self.request(&[&"reset-streaming-sites"]);
        }
        let address = |key| {
            let mistake = |text| wrong_address(text, "an address such as *.example.com");
            query.text(key).map(|text| typed_address(text).map_err(|_| mistake(text))).transpose()
        };
        let Some(site) = query.text("site") else { return Ok(()) };
        let site: SiteName = site.parse().map_err(|_| "Say which site it belongs to.")?;
        if let Some(host) = address("add")? {
            return self.request(&[&"add-streaming-site", &site, &host]);
        }
        if let Some(host) = address("delete")? {
            return self.request(&[&"delete-streaming-site", &site, &host]);
        }
        let host = address("address")?;
        let verb = match query.text("set") {
            Some("on") => "add-streaming-site",
            Some("off") => "remove-streaming-site",
            _ => return Ok(()),
        };
        match host {
            Some(host) => self.request(&[&verb, &site, &host]),
            None => self.request(&[&verb, &site]),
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
                p { "Videos use the most data. A lower quality uses less, and everything else stays fast." }
                h2.section { "Video quality in the profile " (profile) }
                form.settings {
                    input type="hidden" name="streaming" value="";
                    (speed::qualities(Some("Full"), speed, self.settings().speed_unit))
                    button.button { "Save this quality" }
                }
                @if !suggested.is_empty() {
                    h2.section { "These use a lot of data too" }
                    ul data-list="sorted" {
                        @for HeavyAddress { site, host, bytes, .. } in &suggested {
                            li data-key=(host) {
                                span.app { strong { (host) } small { (site) ", " (size(*bytes)) " this month" } }
                                a.quiet aria-label={ "Add " (host) } href=(link(site, &[("add", &host.to_string())])) { "Add" }
                            }
                        }
                    }
                }
                h2.section { "Sites" }
                ul data-list="sorted" { @for addresses in &sites { (entry(addresses, switched == Some(addresses[0].site.to_string().as_str()))) } }
                @if has_changes { div.buttons { a.quiet href="?streaming&reset" { "Reset to Doorman’s own list" } } }
                h2.section { "Another site" }
                p { "Is a site missing? Play a video there, and look under Connections for what uses the most data." }
                form.settings {
                    input type="hidden" name="streaming" value="";
                    input type="text" name="add" required placeholder="*.example.com, or https://…" aria-label="Another address";
                    input type="text" name="site" required maxlength="64" list="sites" placeholder="YouTube, or a new name" aria-label="Its site";
                    datalist id="sites" { @for addresses in &sites { option value=(addresses[0].site) {} } }
                    button.button { "Add this address" }
                }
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
        li data-key=(site) {
            (switch(&site.to_string(), site, None, on > 0))
            span.app { strong { (site) } }
            details open[is_open] {
                summary aria-label={ "Addresses of " (site) } {
                    @if on > 0 && on < addresses.len() { (on) " of " }
                    (addresses.len()) @if addresses.len() == 1 { " address" } @else { " addresses" }
                }
                ul data-list="sorted" {
                    @for StreamingAddress { host, is_on, is_added, .. } in addresses {
                        @let address = host.to_string();
                        li data-key=(address) {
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
