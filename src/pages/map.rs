//! The map with the countries that the apps connect to.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use maud::{Html, html};

use super::Selection;
use crate::countries::world;
use crate::{Countries, Country, Summary, size};

#[derive(Default)]
struct Place<'a> {
    programs: BTreeSet<&'a str>,
    connections: u64,
    bytes: u64,
}

impl Place<'_> {
    /// How dark the country is: from 1 for a few connections to 4 for a thousand or more.
    fn level(&self) -> u32 {
        self.connections.max(1).ilog10().min(3) + 1
    }

    fn connections(&self) -> String {
        format!("{} {}", self.connections, if self.connections == 1 { "connection" } else { "connections" })
    }
}

/// The map, and then the same as a table.
pub(super) fn map(summaries: &[Summary], countries: &Countries, selection: &Selection) -> Html {
    let mut places = BTreeMap::<Country, Place>::new();
    for Summary { latest, count, sent, received, .. } in summaries {
        if let Some(country) = countries.find(latest.address.ip()) {
            let place = places.entry(country).or_default();
            place.programs.insert(latest.program.name());
            place.connections += count;
            place.bytes += sent + received;
        }
    }
    let mut ranking: Vec<(&Country, &Place)> = places.iter().collect();
    ranking.sort_by_key(|(_, place)| Reverse(place.connections));
    let link = |country| Selection { country: Some(country), is_map: false, ..selection.clone() }.address(None);
    html! {
        figure.map {
            svg viewBox="0 0 1000 440" role="group" aria-label="Connections by country" {
                @for (country, name, outline) in world().filter(|(.., outline)| !outline.is_empty()) {
                    @match country.and_then(|country| Some((country, places.get(&country)?))) {
                        Some((country, place)) => {
                            a href=(link(country)) aria-label={ (name) ": " (place.connections()) } {
                                path.{ "level-" (place.level()) } d=(outline) {}
                            }
                        }
                        None => { path d=(outline) {} }
                    }
                }
            }
            div.tip hidden {}
            figcaption {
                "Connections: "
                @for (level, title) in [(1, "1 to 9"), (2, "10 to 99"), (3, "100 to 999"), (4, "1,000 or more")] {
                    span { i.{ "level-" (level) } {} (title) }
                }
            }
        }
        table.countries {
            tr { th { "Country" } th { "Programs" } th.number { "Times" } th.number { "Data" } }
            @for (country, place) in ranking {
                tr {
                    td { a.quiet href=(link(*country)) { (country.name()) } }
                    td { (programs(&place.programs)) }
                    td.number { (place.connections) }
                    td.number { (size(place.bytes)) }
                }
            }
        }
    }
}

/// The first few by name, and how many more there are.
fn programs(names: &BTreeSet<&str>) -> String {
    const SHOWN: usize = 4;
    let first: Vec<&str> = names.iter().copied().take(SHOWN).collect();
    let more = names.len().saturating_sub(SHOWN);
    if more == 0 { first.join(", ") } else { format!("{} and {more} more", first.join(", ")) }
}
