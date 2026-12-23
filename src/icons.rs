//! The icons of sites. The firewall keeps them, so that it asks for each only once in a while.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Hostname, Site, activity};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KEPT: Duration = DAY.saturating_mul(60);

/// What images begin with.
const IMAGES: [(&[u8], &str); 4] = [
    (b"\0\0\x01\0", "image/x-icon"),
    (b"\x89PNG", "image/png"),
    (b"GIF8", "image/gif"),
    (b"\xff\xd8\xff", "image/jpeg"),
];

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

    /// None if it is time to ask the site. It can be empty, because the site had none.
    pub(crate) fn read(&self, home: &Hostname) -> Option<Vec<u8>> {
        let file = self.0.join(home.as_str());
        let age = age(&file)?;
        let icon = fs::read(file).ok()?;
        (age < if icon.is_empty() { DAY * 7 } else { DAY * 30 }).then_some(icon)
    }

    pub(crate) fn save(&self, home: &Hostname, icon: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        for file in fs::read_dir(&self.0)? {
            let file = file?.path();
            if age(&file).is_some_and(|age| age > KEPT) {
                fs::remove_file(file)?;
            }
        }
        fs::write(self.0.join(home.as_str()), icon)
    }
}

fn age(file: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(fs::metadata(file).ok()?.modified().ok()?).ok()
}
