//! The icons of sites. The firewall keeps them, so that it asks for each only once in a while.

use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Hostname, LogLimit, Site, activity};

const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = HOUR.saturating_mul(24);
/// Stands for the icon of a site that didn't answer.
const NO_ANSWER: &[u8] = b"no answer";

/// What images begin with.
const IMAGES: [(&[u8], &str); 4] = [
    (b"\0\0\x01\0", "image/x-icon"),
    (b"\x89PNG", "image/png"),
    (b"GIF8", "image/gif"),
    (b"\xff\xd8\xff", "image/jpeg"),
];

/// The address of the icon that a page names in its header, if that is a plain picture at a host with a name. The host
/// is the page's own.
pub fn icon_in_header(page: &str, host: &str) -> Option<String> {
    let links = page.match_indices('<').filter_map(|(start, _)| link(&page[start + 1..]));
    let icons: Vec<(String, String)> = links.filter_map(|(rel, href)| Some((rel, address(&href, host)?))).collect();
    let named = |wanted: fn(&str) -> bool| {
        icons.iter().find(|(rel, _)| rel.split_whitespace().any(wanted)).map(|(_, address)| address.clone())
    };
    named(|rel| rel == "icon").or_else(|| named(|rel| rel.starts_with("apple-touch-icon")))
}

/// What a `<link>` is for, in lower case, and where it leads. The text begins behind the `<`.
fn link(tag: &str) -> Option<(String, String)> {
    let mut rest = tag.get(..4).filter(|name| name.eq_ignore_ascii_case("link")).map(|_| &tag[4..])?;
    let (mut rel, mut href) = (None, None);
    loop {
        rest = rest.trim_start_matches(|letter: char| letter.is_whitespace() || letter == '/');
        if rest.starts_with('>') {
            return Some((rel?, href?));
        }
        let end = rest.find(|letter: char| letter.is_whitespace() || "=/>".contains(letter))?;
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let Some(value) = rest.strip_prefix('=') else { continue };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|letter| "\"'".contains(*letter));
        let (value, after) = match quote {
            Some(quote) => value[1..].split_once(quote)?,
            None => value.split_at(value.find(|letter: char| letter.is_whitespace() || letter == '>')?),
        };
        rest = after;
        match name.as_str() {
            "rel" => rel = Some(value.to_ascii_lowercase()),
            "href" => href = Some(value.replace("&amp;", "&")),
            _ => {}
        }
    }
}

/// None if it isn't on the web with a host's name, or if it is a drawing, which can be more than a picture.
fn address(href: &str, host: &str) -> Option<String> {
    let href = href.trim();
    let address = if let Some(rest) = href.strip_prefix("//") {
        format!("https://{rest}")
    } else if let Some(path) = href.strip_prefix('/') {
        format!("https://{host}/{path}")
    } else if !href.contains(':') {
        format!("https://{host}/{href}")
    } else {
        href.to_string()
    };
    let path = address.split(['?', '#']).next()?;
    let is_plain = address.chars().all(|letter| letter.is_ascii_graphic()) && !path.ends_with(".svg");
    (is_plain && host_of(&address).is_some()).then_some(address)
}

/// The host of an address such as `https://example.com/icon.png`. None for anything else, such as with a port.
pub(crate) fn host_of(address: &str) -> Option<Hostname> {
    let host = address.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    let has_name = host.contains('.') && host.parse::<IpAddr>().is_err();
    host.parse().ok().filter(|_| has_name)
}

/// None if it isn't an image that can be an icon.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    let is_webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    let image = IMAGES.iter().find(|(start, _)| bytes.starts_with(start)).map(|(_, kind)| *kind);
    image.or(is_webp.then_some("image/webp"))
}

impl Site {
    /// Asks a running firewall for the site's icon. None if there is none, or if no app may connect there.
    pub fn icon(&self, socket: impl AsRef<Path>) -> Option<Vec<u8>> {
        let icon = activity::ask_for_bytes(socket.as_ref(), &format!("icon {}", self.home)).ok()?;
        image_type(&icon).map(|_| icon)
    }

    /// A picture that stands for the icon.
    pub fn letter(&self) -> String {
        let letter = self.name.chars().next().map(|letter| letter.to_uppercase().to_string()).unwrap_or_default();
        let hue = self.home.as_str().bytes().fold(0, |sum: u32, byte| (sum * 31 + u32::from(byte)) % 360);
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'><rect width='32' height='32' rx='8' \
             fill='hsl({hue} 45% 45%)'/><text x='16' y='22.5' font-family='-apple-system, sans-serif' font-size='18' \
             font-weight='600' fill='white' text-anchor='middle'>{letter}</text></svg>"
        )
    }
}

/// A folder with a file for each site.
pub(crate) struct Icons(PathBuf);

impl Icons {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    /// None if it is time to ask the site. It isn't an image if the site had none, or didn't answer lately.
    pub(crate) fn read(&self, home: &Hostname) -> Option<Vec<u8>> {
        let file = self.0.join(home.as_str());
        let age = age(&file)?;
        let icon = fs::read(file).ok()?;
        let time = match &icon[..] {
            NO_ANSWER => HOUR,
            [] => DAY * 7,
            _ => DAY * 30,
        };
        (age < time).then_some(icon)
    }

    pub(crate) fn save_failure(&self, home: &Hostname) -> io::Result<()> {
        self.save(home, NO_ANSWER)
    }

    pub(crate) fn save(&self, home: &Hostname, icon: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        fs::write(self.0.join(home.as_str()), icon)
    }

    /// Icons say which sites someone has visited. So none stays for longer than the log.
    pub(crate) fn forget_old(&self, limit: &LogLimit) -> io::Result<()> {
        limit.time().map_or(Ok(()), |time| self.forget_older(time))
    }

    pub(crate) fn forget(&self) -> io::Result<()> {
        self.forget_older(Duration::ZERO)
    }

    fn forget_older(&self, longest: Duration) -> io::Result<()> {
        let files = match fs::read_dir(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        for file in files {
            let file = file?.path();
            if age(&file).is_some_and(|age| age > longest) {
                fs::remove_file(file)?;
            }
        }
        Ok(())
    }
}

fn age(file: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(fs::metadata(file).ok()?.modified().ok()?).ok()
}
