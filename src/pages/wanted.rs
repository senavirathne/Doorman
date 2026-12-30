use form_urlencoded::Serializer;

use crate::{KnownHost, OWN_PAGES, Site};

/// What the web view wants from its app. The app itself does everything that isn't a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// The window, with a page such as `?schedule`. Without one, that is the profile in use.
    Window(String),
    /// The menu in a window of its own, or back below its icon.
    Pin,
    /// The menu closes, because someone has pressed Escape.
    Close,
    /// A page on the web, in the browser. It is one of Doorman's own, or one of a company that says what a host is for. On
    /// Windows, it can also be a page of the settings.
    Web(&'static str),
    /// The folder with the licenses of all that is in the app.
    Licenses,
    IconOfApp(String),
    IconOfSite(Site),
    /// One of the pages, or a part of one.
    Page,
}

impl Wanted {
    /// Takes an address such as `doorman://window/icon?app=/Applications/Mail.app`.
    pub fn by(address: &str) -> Self {
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let what = path.rsplit_once('/').map_or(path, |(_, what)| what);
        let value = |wanted: &str| {
            let mut pairs = form_urlencoded::parse(query.as_bytes());
            pairs.find_map(|(key, value)| (key == wanted).then(|| value.into_owned()))
        };
        let wanted = match what {
            "open" if query.is_empty() => Some(Self::Window(String::new())),
            "open" => Some(Self::Window(format!("?{query}"))),
            "pin" => Some(Self::Pin),
            "close" => Some(Self::Close),
            "web" if query == "licenses" => Some(Self::Licenses),
            "web" => value("page").and_then(|page| known_page(&page)).map(Self::Web),
            "icon" => {
                let site =
                    value("site").and_then(|host| host.parse().ok()).map(|host| Self::IconOfSite(Site::of(&host)));
                site.or_else(|| value("app").map(Self::IconOfApp))
            }
            _ => None,
        };
        wanted.unwrap_or(Self::Page)
    }
}

/// The type of the letter that stands for a missing icon. No icon has it, because a drawing can be more than a picture.
pub const LETTER: &str = "image/svg+xml";

/// How long a web view may keep what it gets. Only an icon may stay: a page changes, and a site that has a letter can have its
/// icon later.
pub fn cache_control(content_type: &str) -> &'static str {
    let is_icon = content_type.starts_with("image/") && content_type != LETTER;
    if is_icon { "max-age=31536000" } else { "no-store" }
}

/// Where people choose on Windows which icons are next to the clock.
pub const TASKBAR_SETTINGS: &str = "ms-settings:taskbar";

/// Doorman opens no other address, whatever a page says.
fn known_page(address: &str) -> Option<&'static str> {
    let proofs = KnownHost::all().filter_map(|(_, known)| known.proof);
    OWN_PAGES.into_iter().chain([TASKBAR_SETTINGS]).chain(proofs).find(|known| *known == address)
}

/// A link that opens one of these pages.
pub(super) fn web_link(page: &str) -> String {
    format!("web?{}", Serializer::new(String::new()).append_pair("page", page).finish())
}
