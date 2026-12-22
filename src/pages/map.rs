//! The map with the countries that the apps connect to.

use std::collections::BTreeSet;

use maud::{Html, html};

use super::connections::Selection;
use crate::countries::world;
use crate::{Countries, CountrySummary, Summary, by_country, size};

impl CountrySummary<'_> {
    /// How dark the country is: from 1 for a few connections to 4 for a thousand or more.
    fn level(&self) -> u32 {
        self.connections.max(1).ilog10().min(3) + 1
    }

    fn times(&self) -> String {
        format!("{} {}", self.connections, if self.connections == 1 { "connection" } else { "connections" })
    }
}

/// The map, and then the same as a table.
pub(super) fn map(summaries: &[Summary], countries: &Countries, selection: &Selection) -> Html {
    let places = by_country(summaries, countries);
    html! {
        figure.map {
            svg viewBox="0 0 1000 440" role="group" aria-label="Connections by country" {
                @for (country, name, outline) in world().filter(|(.., outline)| !outline.is_empty()) {
                    @match places.iter().find(|place| Some(place.country) == country) {
                        Some(place) => {
                            a href=(selection.list_of(place.country)) aria-label={ (name) ": " (place.times()) } {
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
            @for place in &places {
                tr {
                    td { a.quiet href=(selection.list_of(place.country)) { (place.country.name()) } }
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
