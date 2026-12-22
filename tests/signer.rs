//! Who signed a program.

use doorman::Signer;

#[test]
fn a_signer_has_a_readable_name() {
    let dropbox = Signer::Developer { name: "Dropbox, Inc.".into(), team: "G7HH3F8CAK".into() };
    for (signer, text) in
        [(Signer::Apple, "Apple"), (Signer::Nobody, "nobody"), (dropbox, "Dropbox, Inc. (G7HH3F8CAK)")]
    {
        assert_eq!((signer.to_string().as_str(), text.parse()), (text, Ok(signer)));
    }
    for wrong in ["", "Dropbox, Inc.", "(G7HH3F8CAK)", "Dropbox ()"] {
        assert!(wrong.parse::<Signer>().is_err(), "{wrong:?}");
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
