//! Which country an address is in, by a table from public records. `Scripts/countries.py` says how it looks.

use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use crate::{Invalid, countries_path};

/// Each line has a country's letters, its name, and its outline on a map that is 1000 wide and 440 high. The last
/// line is for land that no letters stand for. From Natural Earth's countries at 1:110 million, in the public
/// domain, by way of world-atlas and d3-geo's Equal Earth projection. Small countries are a dot.
const WORLD: &str = include_str!("pages/world.tsv");

/// A country, by its two letters in ISO 3166.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Country([u8; 2]);

impl Country {
    pub fn name(self) -> &'static str {
        world().find(|(country, ..)| *country == Some(self)).map_or("another country", |(_, name, _)| name)
    }

    /// By its name or its two letters, whatever the case.
    pub(crate) fn named(text: &str) -> Option<Self> {
        let is_this =
            |country: &Self, name: &str| name.eq_ignore_ascii_case(text) || country.code().eq_ignore_ascii_case(text);
        world()
            .filter_map(|(country, name, _)| Some((country?, name)))
            .find(|(country, name)| is_this(country, name))
            .map(|(country, _)| country)
    }

    pub fn code(&self) -> &str {
        str::from_utf8(&self.0).expect("two letters")
    }
}

/// All countries, with their names and outlines.
pub(crate) fn world() -> impl Iterator<Item = (Option<Country>, &'static str, &'static str)> {
    WORLD.lines().filter_map(|line| {
        let (country, rest) = line.split_once('\t')?;
        let (name, outline) = rest.split_once('\t')?;
        Some((country.parse().ok(), name, outline))
    })
}

/// Where addresses are, as far as public records say.
#[derive(Default)]
pub struct Countries {
    ipv4: Vec<[u8; 6]>,
    ipv6: Vec<[u8; 10]>,
}

impl Countries {
    /// The table that comes with Doorman. It takes a moment to read, so that happens once, when someone needs it.
    pub fn shipped() -> &'static Self {
        static TABLE: OnceLock<Countries> = OnceLock::new();
        TABLE.get_or_init(|| Self::load(countries_path()).unwrap_or_default())
    }

    pub fn load(table: impl AsRef<Path>) -> io::Result<Self> {
        fs::read(table).map(|table| table.as_slice().into())
    }

    pub fn is_empty(&self) -> bool {
        self.ipv4.is_empty() && self.ipv6.is_empty()
    }

    /// None if the address isn't on the internet, or nobody knows.
    pub fn find(&self, address: IpAddr) -> Option<Country> {
        match address.to_canonical() {
            IpAddr::V4(address) => entry(&self.ipv4, &address.octets()),
            IpAddr::V6(address) => entry(&self.ipv6, address.octets().first_chunk::<8>()?),
        }
    }
}

/// The country of the last entry that starts before the address, or at it.
fn entry<const LENGTH: usize>(entries: &[[u8; LENGTH]], address: &[u8]) -> Option<Country> {
    let after = entries.partition_point(|entry| entry[..address.len()] <= *address);
    let (_, letters) = entries.get(after.checked_sub(1)?)?.split_at(address.len());
    str::from_utf8(letters).ok()?.parse().ok()
}

impl From<&[u8]> for Countries {
    /// Leaves out what isn't a whole entry.
    fn from(table: &[u8]) -> Self {
        let Some((count, entries)) = table.split_first_chunk() else { return Self::default() };
        let middle = (u32::from_be_bytes(*count) as usize).saturating_mul(6).min(entries.len());
        let (ipv4, ipv6) = entries.split_at(middle);
        let whole = |entry: &[u8]| entry.try_into().ok();
        Self {
            ipv4: ipv4.chunks(6).filter_map(whole).collect(),
            ipv6: ipv6.chunks(10).filter_map(|entry| entry.try_into().ok()).collect(),
        }
    }
}

impl FromStr for Country {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let letters: [u8; 2] = text.as_bytes().try_into().map_err(|_| Invalid)?;
        if letters.iter().all(u8::is_ascii_uppercase) { Ok(Self(letters)) } else { Err(Invalid) }
    }
}

impl fmt::Display for Country {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self.code())
    }
}
