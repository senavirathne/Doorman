//! Who has signed a program, as far as macOS can confirm it.

use doorman::{Check, Signer, Unverified, error_of_system};

fn dropbox() -> Signer {
    Signer::Developer { name: "Dropbox, Inc.".into(), team: "G7HH3F8CAK".into() }
}

/// An older version of Doorman shows the log too, and takes the word in front for a name.
#[test]
fn the_log_has_what_macos_has_found_out() {
    let code = -67061;
    for (signer, text) in [
        (Signer::Apple, "Apple"),
        (dropbox(), "Dropbox, Inc. (G7HH3F8CAK)"),
        (Unverified::AdHoc.into(), "unverified (ad hoc)"),
        (Unverified::Certificate.into(), "unverified (certificate)"),
        (Unverified::Unsigned.into(), "unverified (unsigned)"),
        (Unverified::Invalid { check: Check::Program, code }.into(), "unverified (invalid program -67061)"),
        (Unverified::Unavailable { check: Check::File, code: 100_002 }.into(), "unverified (unavailable file 100002)"),
        (Unverified::Quit.into(), "unverified (quit)"),
        (Unverified::Legacy.into(), "nobody"),
    ] {
        assert_eq!((signer.to_string().as_str(), text.parse()), (text, Ok(signer)));
    }
    for wrong in ["", "Dropbox, Inc.", "(G7HH3F8CAK)", "Dropbox ()", "unverified (invalid -67061)"] {
        assert!(wrong.parse::<Signer>().is_err(), "{wrong:?}");
    }
}

/// These give people different reasons to act.
#[test]
fn people_read_what_is_confirmed_and_what_is_not() {
    let label = |text: &str| text.parse::<Signer>().unwrap().label();
    for (text, expected) in [
        ("Apple", "Apple"),
        ("Dropbox, Inc. (G7HH3F8CAK)", "Dropbox, Inc. (G7HH3F8CAK)"),
        ("unverified (ad hoc)", "Ad hoc signature · publisher unverified"),
        (
            "unverified (certificate)",
            if cfg!(windows) { "Certificate not trusted" } else { "Certificate not from Apple" },
        ),
        ("unverified (unsigned)", "No signature · publisher unknown"),
        ("unverified (invalid program -67061)", &format!("Invalid signature · {}", error_of_system(-67061))),
        ("unverified (unavailable file 100002)", &format!("Signature not checked · {}", error_of_system(100_002))),
        ("unverified (quit)", "Signature not checked · the program had quit"),
        ("nobody", "Legacy result · reason unavailable"),
    ] {
        assert!(label(text).starts_with(expected), "{}", label(text));
    }
}

/// The codes of Apple's framework, from <Security/CSCommon.h>.
#[test]
fn only_some_errors_say_something_about_the_program() {
    let because = |code| Unverified::because(Check::Program, code);
    assert_eq!(because(-67062), Unverified::Unsigned);
    assert_eq!(because(-67065), Unverified::Quit);
    assert_eq!(because(-66996), Unverified::Certificate, "it is valid, but nobody trusts who made it");
    for changed in [-67061, -67063, -67045, -67054, -67030, -66992, -2_147_409_652] {
        assert_eq!(because(changed), Unverified::Invalid { check: Check::Program, code: changed });
    }
    for unclear in [-67068, -67060, -67048, 100_001, 100_002, -1, 12_345] {
        assert_eq!(because(unclear), Unverified::Unavailable { check: Check::Program, code: unclear });
    }
}

#[test]
fn some_results_are_no_answer() {
    let is_conclusive = |text: &str| text.parse::<Signer>().unwrap().is_conclusive();
    for answer in ["Apple", "Dropbox, Inc. (G7HH3F8CAK)", "unverified (ad hoc)", "unverified (unsigned)"] {
        assert!(is_conclusive(answer), "{answer}");
    }
    assert!(is_conclusive("unverified (certificate)") && is_conclusive("unverified (invalid program -67061)"));
    for no_answer in ["unverified (quit)", "unverified (unavailable program -67048)", "nobody"] {
        assert!(!is_conclusive(no_answer), "{no_answer}");
    }
}

/// From the names on their certificates.
#[test]
fn a_certificate_names_the_developer() {
    let name = |certificate: &str| Signer::developer(certificate, "G7HH3F8CAK").to_string();
    assert_eq!(name("Developer ID Application: Dropbox, Inc. (G7HH3F8CAK)"), "Dropbox, Inc. (G7HH3F8CAK)");
    assert_eq!(name("Apple Development: Jane Doe (ABCDE12345)"), "Jane Doe (G7HH3F8CAK)");
    assert_eq!(name("Apple Mac OS Application Signing"), "App Store (G7HH3F8CAK)");
    assert_eq!(name("Developer ID Application: \u{7}Tab\there (G7HH3F8CAK)"), "Tab here (G7HH3F8CAK)");
}

/// Windows has no number for a developer. A new certificate of the same company has to count as the same signer.
#[test]
fn a_publisher_on_windows_is_recognized_again() {
    let mozilla = Signer::publisher("Mozilla Corporation", ["San Francisco", "California", "US"]);
    assert_eq!(mozilla, Signer::publisher("Mozilla Corporation", ["San Francisco", "California", "US"]));
    let others = [
        ("Mozilla Corporation", ["San Francisco", "California", "DE"]),
        ("Mozilla Corp", ["San Francisco", "California", "US"]),
    ];
    for (name, place) in others {
        assert_ne!(mozilla, Signer::publisher(name, place));
    }
    let text = mozilla.to_string();
    assert!(
        text.starts_with("Mozilla Corporation (") && text.len() == "Mozilla Corporation (0123456789)".len(),
        "{text}"
    );
    assert_eq!(text.parse(), Ok(mozilla), "it can be saved");
}

#[test]
fn an_error_of_windows_says_what_is_wrong() {
    let because = |code: u32| Unverified::because_of_windows(Check::Program, code.cast_signed());
    assert_eq!(because(0x800b_0100), Unverified::Unsigned);
    assert_eq!(because(0x800b_0109), Unverified::Certificate);
    assert!(
        matches!(because(0x8009_6010), Unverified::Invalid { check: Check::Program, .. }),
        "somebody has changed it"
    );
    let busy = because(0x8007_0020);
    assert!(matches!(busy, Unverified::Unavailable { .. }), "another program uses the file, which says nothing");
    assert!(!Signer::from(busy).is_conclusive());
}
