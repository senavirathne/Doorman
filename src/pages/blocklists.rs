//! The page with the switches for blocklists.

use maud::{Html, html};

use super::brief;
use crate::{BlocklistStatus, End, ListAddress, Moment};

/// Lists to choose from: https://github.com/StevenBlack/hosts
const SUGGESTIONS: [(&str, &str); 5] = [
    ("Ads, trackers and malware", "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts"),
    ("Gambling", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/gambling-only/hosts"),
    ("Adult sites", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/porn-only/hosts"),
    ("Social networks", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/social-only/hosts"),
    ("Fake news", "https://raw.githubusercontent.com/StevenBlack/hosts/master/alternates/fakenews-only/hosts"),
];

/// The suggestions, and then the lists that someone added.
pub(super) fn page(chosen: &[ListAddress], status: &[BlocklistStatus], now: Moment) -> Html {
    let is_suggested = |address: &str| SUGGESTIONS.iter().any(|(_, suggestion)| *suggestion == address);
    let others = chosen.iter().map(ToString::to_string).filter(|address| !is_suggested(address));
    let lists = SUGGESTIONS.map(|(title, address)| (title.to_string(), address.to_string())).into_iter();
    html! {
        h1 { "Blocklists" }
        p { "Doorman blocks the hosts on these lists for every app and in every profile. Only a rule that names a host or its domain comes first." }
        ul {
            @for (title, address) in lists.chain(others.map(|address| (address.clone(), address))) {
                @let is_chosen = chosen.iter().any(|other| other.to_string() == address);
                @let change = if is_chosen { "remove-list" } else { "add-list" };
                @let list = status.iter().find(|list| is_chosen && list.address.to_string() == address);
                li {
                    a.switch role="checkbox" aria-checked=(is_chosen) aria-label=(title) href={ "?blocklists&" (change) "=" (address) } {}
                    span.app {
                        strong { (title) }
                        @if title != address { small { (address) } }
                        @if let Some(problem) = list.and_then(|list| list.problem.as_ref()) { small { "Couldn’t download it. " (problem) } }
                    }
                    @if let Some(BlocklistStatus { hosts, updated: Some(updated), .. }) = list {
                        span.amount { (grouped(*hosts)) " hosts" small { "updated " (brief(End::At(*updated), now)) } }
                    }
                }
            }
        }
        form {
            input type="hidden" name="blocklists" value="";
            label for="add-list" { "Another list" }
            input id="add-list" type="text" name="add-list" required placeholder="https://";
            button.button { "Add this list" }
        }
        p { "Doorman reads hosts files, lists of domains, and the rules of ad blockers that are about whole domains, such as ||example.com^." }
    }
}

/// Such as 91,974.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev().map(|group| str::from_utf8(group).expect("digits"));
    groups.collect::<Vec<_>>().join(",")
}
