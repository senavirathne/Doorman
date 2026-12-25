//! Names that look like a well-known site, but belong to somebody else, such as `paypa1.com`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Hostname;
use crate::site::domain_of;

/// Sites that criminals like to imitate. Short names aren't there, because too many others look like them.
const WELL_KNOWN: &str = include_str!("well-known.txt");
/// Each line has a letter, and those of other alphabets that look like it. They come from Unicode's `confusables.txt`.
/// Letters with accents are there too.
const LOOK_ALIKES: &str = include_str!("look-alikes.tsv");
/// Two letters that look like another one.
const PAIRS: [(&str, u8); 2] = [("rn", b'm'), ("vv", b'w')];

/// Each well-known name with its site, such as `paypal` with `paypal.com`.
static SITES: LazyLock<Vec<(&str, &str)>> =
    LazyLock::new(|| WELL_KNOWN.lines().filter_map(|site| Some((site.split_once('.')?.0, site))).collect());
static LETTERS: LazyLock<HashMap<char, char>> = LazyLock::new(|| {
    let lines = LOOK_ALIKES.lines().filter_map(|line| line.split_once('\t'));
    lines.flat_map(|(letter, others)| others.chars().zip(letter.chars().cycle())).collect()
});

/// The well-known site that a host's name looks like, although it is another one.
pub fn imitated(host: &Hostname) -> Option<&'static str> {
    let name = domain_of(host).split('.').next()?;
    let decoded = name.strip_prefix("xn--").map(decode).unwrap_or_else(|| Some(name.to_string()))?;
    let plain: String = decoded.chars().map(|letter| LETTERS.get(&letter).copied().unwrap_or(letter)).collect();
    let found = SITES.iter().find(|(known, _)| name != *known && looks_like(plain.as_bytes(), known.as_bytes()));
    found.map(|(_, site)| *site)
}

/// Whether each part of the text is the next letter of the name, or looks like it.
fn looks_like(text: &[u8], name: &[u8]) -> bool {
    let (Some((first, rest)), Some((letter, others))) = (text.split_first(), name.split_first()) else {
        return text.is_empty() && name.is_empty();
    };
    let is_pair = |(pair, whole): &(&str, u8)| whole == letter && text.starts_with(pair.as_bytes());
    let is_alike = first == letter || digit_for(*letter) == Some(*first);
    is_alike && looks_like(rest, others) || PAIRS.iter().any(is_pair) && looks_like(&text[2..], others)
}

fn digit_for(letter: u8) -> Option<u8> {
    Some(match letter {
        b'o' => b'0',
        b'l' | b'i' => b'1',
        b'e' => b'3',
        b'a' => b'4',
        b's' => b'5',
        b't' => b'7',
        b'b' => b'8',
        b'g' => b'9',
        _ => return None,
    })
}

/// The letters behind a name in Punycode, without its `xn--`. None if it isn't valid. See RFC 3492.
fn decode(name: &str) -> Option<String> {
    const BASE: u32 = 36;
    let (start, rest) = name.rsplit_once('-').unwrap_or(("", name));
    let mut letters: Vec<char> = start.chars().collect();
    let (mut code, mut index, mut bias) = (128_u32, 0_u32, 72_u32);
    let digit_of = |byte: u8| match byte {
        b'a'..=b'z' => Some(u32::from(byte - b'a')),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 26),
        _ => None,
    };
    let mut digits = rest.bytes().map(digit_of).peekable();
    while digits.peek().is_some() {
        let (before, mut weight) = (index, 1_u32);
        for step in (BASE..).step_by(BASE as usize) {
            let digit = digits.next()??;
            index = index.checked_add(digit.checked_mul(weight)?)?;
            let threshold = step.saturating_sub(bias).clamp(1, 26);
            if digit < threshold {
                break;
            }
            weight = weight.checked_mul(BASE - threshold)?;
        }
        let count = letters.len() as u32 + 1;
        bias = adapted(index - before, count, before == 0);
        code = code.checked_add(index / count)?;
        letters.insert((index % count) as usize, char::from_u32(code)?);
        index = index % count + 1;
    }
    Some(letters.into_iter().collect())
}

/// How large the next number in Punycode probably is.
fn adapted(change: u32, count: u32, is_first: bool) -> u32 {
    let mut change = if is_first { change / 700 } else { change / 2 };
    change += change / count;
    let mut bias = 0;
    while change > 455 {
        change /= 35;
        bias += 36;
    }
    bias + 36 * change / (change + 38)
}
