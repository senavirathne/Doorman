//! Where an address is.

use std::process::Command;

use doorman::{Countries, Country};

/// As `Scripts/countries.py` makes it.
fn table() -> Countries {
    let folder = std::env::temp_dir().join(format!("doorman-countries-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| folder.join(name);
    let ipv4 = "1.0.0.0,1.0.0.255,AU\n1.0.1.0,1.0.3.255,CN\n1.0.4.0,1.0.4.255,CN\n112.134.0.0,112.135.255.255,LK\n";
    std::fs::write(file("ipv4"), format!("{ipv4}223.255.255.0,223.255.255.255,AU\n")).unwrap();
    std::fs::write(
        file("ipv6"),
        "2001:200::,2001:200:ffff:ffff:ffff:ffff:ffff:ffff,JP\n2a02:2e0::,2a02:2e7:ffff:ffff:ffff:ffff:ffff:ffff,DE\n",
    )
    .unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/Scripts/countries.py");
    let result = Command::new("python3").arg(script).args(["ipv4", "ipv6", "table"].map(file)).status().unwrap();
    assert!(result.success());
    let countries = Countries::load(file("table")).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    countries
}

#[test]
fn finds_the_country_of_an_address() {
    let countries = table();
    let find = |address: &str| countries.find(address.parse().unwrap()).map(|country| country.to_string());
    for (address, country) in [
        ("1.0.0.0", "AU"),
        ("1.0.0.255", "AU"),
        ("1.0.1.0", "CN"),
        ("1.0.4.255", "CN"),
        ("112.135.255.255", "LK"),
        ("223.255.255.255", "AU"),
        ("2001:200::1", "JP"),
        ("2a02:2e0:3fe:1001:7777:772e:2:85", "DE"),
        ("::ffff:112.134.0.1", "LK"),
    ] {
        assert_eq!(find(address).as_deref(), Some(country), "{address}");
    }
    for address in [
        "0.0.0.0",
        "1.0.5.0",
        "192.168.8.1",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "2001:201::",
        "fe80::1",
        "2a02:2e8::",
    ] {
        assert_eq!(find(address), None, "{address}");
    }
}

#[test]
fn a_country_has_two_letters_and_a_name() {
    let country = |code: &str| code.parse::<Country>().map(Country::name);
    assert_eq!(country("LK"), Ok("Sri Lanka"));
    assert_eq!(country("XX"), Ok("another country"), "the table can know more than this version");
    for wrong in ["", "L", "lk", "LKA", "L1"] {
        assert!(wrong.parse::<Country>().is_err(), "{wrong:?}");
    }
}

#[test]
fn does_without_a_table() {
    let address = "112.134.0.1".parse().unwrap();
    assert_eq!(Countries::default().find(address), None);
    for broken in [&b""[..], b"\0", b"\xff\xff\xff\xff", b"\0\0\0\x01\x01\0\0\0L"] {
        assert_eq!(Countries::from(broken).find(address), None);
    }
}
