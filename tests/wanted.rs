//! What the web view with Doorman's pages asks its app for, on a Mac and on Windows.

use doorman::{GUIDE, KnownHost, LETTER, Site, TASKBAR_SETTINGS, Wanted, cache_control};

fn by(address: &str) -> Wanted {
    Wanted::by(&format!("doorman://window/{address}"))
}

#[test]
fn an_address_says_what_the_app_has_to_do() {
    assert_eq!(by("open"), Wanted::Window(String::new()));
    assert_eq!(by("open?schedule"), Wanted::Window("?schedule".to_string()));
    assert_eq!(
        by("open?why&app=/usr/bin/curl&to=a.example"),
        Wanted::Window("?why&app=/usr/bin/curl&to=a.example".into())
    );
    assert_eq!((by("pin"), by("close")), (Wanted::Pin, Wanted::Close));
    assert_eq!(by("web?licenses"), Wanted::Licenses);
    assert_eq!(by("icon?app=%2FApplications%2FMail.app"), Wanted::IconOfApp("/Applications/Mail.app".to_string()));
    assert_eq!(by("icon?app=C%3A%5CMail%5CMail.exe"), Wanted::IconOfApp(r"C:\Mail\Mail.exe".to_string()));
    assert_eq!(by("icon?site=static.xx.fbcdn.net"), Wanted::IconOfSite(Site::of(&"facebook.com".parse().unwrap())));
}

#[test]
fn everything_else_is_a_page() {
    for address in ["", "?", "?menu", "?connections&open=a", "?app=/open", "pages.js", "mode", "asking", "favicon.ico"]
    {
        assert_eq!(by(address), Wanted::Page, "{address}");
    }
}

/// A page changes, and a site that has a letter now can have its icon later.
#[test]
fn a_web_view_keeps_only_real_icons() {
    assert_eq!(["image/png", "image/x-icon"].map(cache_control), ["max-age=31536000"; 2]);
    assert_eq!([LETTER, "text/html", "text/javascript"].map(cache_control), ["no-store"; 3]);
}

/// Whatever a page says, such as because of a strange name in the log.
#[test]
fn only_known_pages_open_in_the_browser() {
    assert_eq!(by(&format!("web?page={GUIDE}")), Wanted::Web(GUIDE));
    let proof = KnownHost::all().find_map(|(_, known)| known.proof).unwrap();
    assert_eq!(by(&format!("web?page={proof}")), Wanted::Web(proof));
    assert_eq!(by(&format!("web?page={TASKBAR_SETTINGS}")), Wanted::Web(TASKBAR_SETTINGS));
    for page in ["https://evil.example/", "file:///etc/passwd", "calc.exe", "ms-settings:privacy", ""] {
        assert_eq!(by(&format!("web?page={page}")), Wanted::Page, "{page}");
    }
}
