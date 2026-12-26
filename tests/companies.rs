//! Who is behind a host, what it is for, and who made an app.

use std::collections::HashSet;

use doorman::{Hostname, KnownHost, Ownership, Role, Signer, Source};

fn host(name: &str) -> Hostname {
    name.parse().unwrap()
}

fn known(name: &str) -> Option<(&'static str, Role)> {
    KnownHost::find(&host(name)).map(|known| (known.company, known.role))
}

/// A list covers `datadoghq.com`, but the site where people read about it isn't the same as the hosts for the data.
#[test]
fn the_most_specific_entry_counts() {
    assert_eq!(known("browser-intake-us5-datadoghq.com"), Some(("Datadog", Role::Errors)));
    assert_eq!(known("http-intake.logs.us5.datadoghq.com"), Some(("Datadog", Role::Errors)));
    assert_eq!(known("o1137031.ingest.us.sentry.io"), Some(("Sentry", Role::Errors)));
    assert_eq!(known("firebase-settings.crashlytics.com"), Some(("Google", Role::Errors)));
    assert_eq!(known("d1a2b3.cloudfront.net"), Some(("Amazon", Role::Hosting)));
    assert_eq!((known("example.com"), known("notdatadoghq.com")), (None, None));
}

/// Whoever wants to check it finds the page. An app can only need a host if somebody says so.
#[test]
fn each_entry_can_be_read_and_most_have_a_proof() {
    let mut hosts = HashSet::new();
    for (name, known) in KnownHost::all() {
        assert!(known.proof.is_none_or(|proof| proof.starts_with("https://") && !proof.contains(' ')), "{name}");
        assert!(name.parse::<Hostname>().is_ok() && hosts.insert(name), "{name}");
    }
    let proven = KnownHost::all().filter(|(_, known)| known.proof.is_some()).count();
    assert!(hosts.len() > 150 && proven * 2 > hosts.len(), "{proven} of {}", hosts.len());
}

/// That is a guess, so whoever says something about the host itself counts more.
#[test]
fn a_name_can_say_what_a_host_is_for() {
    let role = |name: &str| Role::of(&host(name));
    for (name, guess) in [
        ("telemetry.example.com", Role::Statistics),
        ("eu-metrics.example.com", Role::Statistics),
        ("ads.example.com", Role::Ads),
        ("crash-reports.example.com", Role::Errors),
        ("telemetry.openai.com", Role::Statistics),
        ("telem-edge.smartscreen.microsoft.com", Role::Statistics),
        ("metrics.d1a2b3.cloudfront.net", Role::Statistics),
    ] {
        assert_eq!(role(name), Some((guess, Source::Name)), "{name}");
    }
    for name in ["uploads.example.com", "adsl.example.com", "example.ads", "d1a2b3.cloudfront.net", "example.com"] {
        assert_eq!(role(name), None, "{name}");
    }
    assert!(matches!(role("api.openai.com"), Some((Role::Service, Source::Company("OpenAI", _)))));
    assert!(matches!(role("telemetry.mixpanel.com"), Some((Role::Statistics, Source::Company("Mixpanel", _)))));
    assert_eq!(role("www.google-analytics.com"), Some((Role::Statistics, Source::PublicLists)));
}

/// Otherwise Doorman would call it right that a list blocks something that an app needs.
#[test]
fn no_word_is_in_a_harmless_name_of_a_known_company() {
    let needed = KnownHost::all().filter(|(_, known)| !known.role.is_optional()).map(|(name, _)| name);
    let sites = include_str!("../src/sites.tsv").lines().filter(|line| !line.starts_with("Google ads\t"));
    let sites = sites.flat_map(|line| line.split('\t').nth(2).unwrap().split(' '));
    let names: Vec<String> = needed.chain(sites).map(|name| format!("x.{}", name.replace('*', "x"))).collect();
    assert!(names.len() > 250, "{}", names.len());
    for name in names {
        let guess = Role::of(&host(&name)).filter(|(_, source)| *source == Source::Name);
        assert_eq!(guess, None, "{name}");
    }
    for name in ["telemundo.example.com", "telematics.example.com", "mytelem.example.com", "example.telem"] {
        assert_eq!(Role::of(&host(name)), None, "{name}");
    }
}

/// The certificate says who made an app. In the App Store, only the team does.
#[test]
fn knows_which_hosts_belong_to_the_maker_of_an_app() {
    let by = |text: &str| text.parse::<Signer>().unwrap();
    let ownership = |signer: &str, name: &str| Ownership::of(Some(&by(signer)), Some(&host(name)));
    assert_eq!(ownership("Anthropic PBC (Q6L2SF6YDW)", "s-cdn.anthropic.com"), Ownership::Same("Anthropic"));
    assert_eq!(ownership("App Store (57T9237FN3)", "media.fcmb1-2.fna.whatsapp.net"), Ownership::Same("Meta"));
    assert_eq!(ownership("WhatsApp Inc. (57T9237FN3)", "static.xx.fbcdn.net"), Ownership::Same("Meta"));
    assert_eq!(ownership("Anthropic PBC (Q6L2SF6YDW)", "browser-intake-datadoghq.com"), Ownership::Other("Datadog"));
    for host in ["www.icloud.com", "api.apple-cloudkit.com", "token.safebrowsing.apple"] {
        assert_eq!(ownership("Apple", host), Ownership::Same("Apple"), "{host}");
    }
    assert_eq!(ownership("nobody", "watchdog-prod-eus-01.githubapp.com"), Ownership::Other("GitHub"));
    assert_eq!(ownership("nobody", "www.google.com"), Ownership::Other("Google"));
    assert_eq!(ownership("nobody", "d1a2b3.cloudfront.net"), Ownership::Rented("Amazon"));

    // Nobody has written these down, but their name says it.
    assert_eq!(ownership("Bitwarden Inc. (LTZ2PFU5D6)", "icons.bitwarden.net"), Ownership::Probably);
    assert_eq!(ownership("Bitwarden Inc. (LTZ2PFU5D6)", "bitwarden.example.com"), Ownership::Unknown);
    assert_eq!(ownership("App Store (AAAAAAAAAA)", "app.example"), Ownership::Unknown);
    // A name that someone else could have too says nothing.
    assert_eq!(ownership("Go Studio (AAAAAAAAAA)", "go.dev"), Ownership::Unknown);
}
