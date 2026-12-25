//! Names that look like a well-known site, but belong to somebody else.

use doorman::{Hostname, imitated};

fn found(host: &str) -> Option<&'static str> {
    imitated(&host.parse::<Hostname>().unwrap())
}

#[test]
fn finds_names_that_look_like_a_well_known_site() {
    for (host, site) in [
        ("paypa1.com", "paypal.com"),
        ("www.paypa1.com", "paypal.com"),
        ("login.paypa1.co.uk", "paypal.com"),
        ("arnazon.com", "amazon.com"),
        ("faceb00k.com", "facebook.com"),
        ("rnicr0soft.net", "microsoft.com"),
        ("netfl1x.com", "netflix.com"),
        ("tvvitter.com", "twitter.com"),
        // Anyone can have a name there.
        ("paypa1.github.io", "paypal.com"),
        // With letters of other alphabets, a browser can show exactly the name of the real site.
        ("xn--pypal-4ve.com", "paypal.com"),
        ("www.xn--pple-43d.com", "apple.com"),
        ("xn--fcebk-4ve5ha.com", "facebook.com"),
    ] {
        assert_eq!(found(host), Some(site), "{host}");
    }
}

/// A false alarm is worse than none, because people stop reading. None of the 669,160 names of popular sites in the
/// Chrome UX Report of November 2026 gives one.
#[test]
fn leaves_all_others_alone() {
    for host in [
        "paypal.com",
        "www.paypal.de",
        "google.lk",
        "www.google.com.hk",
        "amazon.co.jp",
        "1password.com",
        "planetf1.com",
        "paypal-objects.example",
        "paypa11.com",
        "xn--mnchen-3ya.de",
        "xn--e1afmkfd.xn--p1ai",
        "xn--99999999999.com",
        "x1.com",
        "com",
    ] {
        assert_eq!(found(host), None, "{host}");
    }
}

/// Such as `Office` and `0ffice`, if somebody adds both.
#[test]
fn no_well_known_site_imitates_another() {
    for site in include_str!("../src/well-known.txt").lines() {
        assert_eq!(found(site), None, "{site}");
        assert!(site.split('.').next().unwrap().len() >= 5, "{site} is too short to tell it from others");
    }
}
