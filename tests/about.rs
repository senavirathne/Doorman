//! What Doorman says about itself.

use std::fs;
use std::path::PathBuf;

use doorman::{About, OS, PC, VERSION};

/// The text that the installer has written about this name, next to the rules.
fn about(name: &str, installed: Option<&str>) -> About {
    let rules: PathBuf = std::env::temp_dir().join(format!("doorman-about-{name}-{}.rules", std::process::id()));
    let file = rules.with_extension("installed");
    if let Some(text) = installed {
        fs::write(&file, text).unwrap();
    }
    let about = About::load(&rules);
    let _ = fs::remove_file(file);
    about
}

/// The installer adds a line each time.
#[test]
fn it_knows_since_when_it_is_on_this_mac() {
    let times = |about: &About| [about.installed, about.updated].map(|time| time.map(|time| time.to_string()));
    let some = |time: &str| Some(time.to_string());
    let twice = "2026-12-22 23:10:05 0.3.0\n2026-12-24 08:00:00 0.6.0\n2026-12-25 18:20:30 0.8.0-beta.3\n";
    assert_eq!(times(&about("twice", Some(twice))), [some("2026-12-22 23:10:05"), some("2026-12-25 18:20:30")]);
    assert_eq!(times(&about("once", Some(&twice[..26]))), [some("2026-12-22 23:10:05"), None]);
    assert_eq!(times(&about("never", None)), [None, None], "an earlier version didn't write it down");
    assert_eq!(times(&about("mistake", Some("yesterday\n\n"))), [None, None]);
}

/// Someone can copy it into a report, so it says nothing about what they do with their Mac.
#[test]
fn its_text_has_what_a_report_needs() {
    let text = about("text", Some("2026-12-22 23:10:05 0.3.0\n2026-12-25 18:20:30 0.7.3\n")).to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], format!("Doorman {VERSION}"));
    assert_eq!(lines[1..3], ["Installed: 2026-12-22 23:10", "Updated: 2026-12-25 18:20"]);
    assert!(lines[3].starts_with(&format!("This {PC}: {OS}")), "{text}");
    assert_eq!(lines[4..], ["License: MIT"]);
}

/// macOS and its installer read the version there. They only take numbers.
#[test]
fn every_part_has_the_same_version() {
    let numbers = VERSION.split('-').next().unwrap();
    for file in ["App/Info.plist", "App/Approval.plist"] {
        let text = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        let version = text.split("<key>CFBundleShortVersionString</key>").nth(1).unwrap().split("</string>").next();
        assert_eq!(version.unwrap().trim(), format!("<string>{numbers}"), "{file}");
    }
}
