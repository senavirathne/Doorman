//! Public lists of hosts that serve ads, track people or spread malware.

use std::fs;
use std::io::ErrorKind;

use doorman::{Blocklist, BlocklistStatus, ListAddress, Subscriptions};

fn covers(list: &str, host: &str) -> bool {
    Blocklist::from(list).contains(&host.parse().unwrap())
}

const HOSTS_FILE: &str = "\
# Title: some hosts
127.0.0.1 localhost
::1 localhost ip6-localhost
fe80::1%lo0 localhost
0.0.0.0 0.0.0.0

0.0.0.0 ads.example.com tracker.example.com # two of them
0.0.0.0\tWWW.Example.NET
";

#[test]
fn a_hosts_file_names_single_hosts() {
    assert_eq!(Blocklist::from(HOSTS_FILE).len(), 3);
    for host in ["ads.example.com", "tracker.example.com", "www.example.net"] {
        assert!(covers(HOSTS_FILE, host), "{host}");
    }
    for host in ["example.com", "x.ads.example.com", "localhost", "example.net"] {
        assert!(!covers(HOSTS_FILE, host), "{host}");
    }
}

#[test]
fn a_list_of_domains_covers_what_is_below_them() {
    let list = "# Title: some domains\n\nexample.com\n*.tracker.net\n";
    assert_eq!(Blocklist::from(list).len(), 2);
    for host in ["example.com", "ads.example.com", "a.b.tracker.net", "tracker.net"] {
        assert!(covers(list, host), "{host}");
    }
    for host in ["myexample.com", "example.com.org", "com", "net"] {
        assert!(!covers(list, host), "{host}");
    }
}

/// Such lists have more kinds of rules, which are about parts of pages. They must not block a whole site.
#[test]
fn takes_whole_domains_from_adblock_rules() {
    let list = "\
[Adblock Plus 2.0]
! Title: some rules
||ads.example.com^
@@||good.example.com^
||third.example.com^$third-party
||path.example.com/banner^
example.org##.banner
example.org#@#.ad
/ads/*
adsense
";
    assert_eq!(Blocklist::from(list).len(), 1);
    assert!(covers(list, "ads.example.com") && covers(list, "x.ads.example.com"));
    for host in ["good.example.com", "third.example.com", "path.example.com", "example.org", "adsense"] {
        assert!(!covers(list, host), "{host}");
    }
}

#[test]
fn a_list_has_an_encrypted_address() {
    let address = "https://example.com/lists/ads.txt?format=hosts";
    assert_eq!(address.parse::<ListAddress>().unwrap().to_string(), address);
    for wrong in [
        "",
        "example.com/ads.txt",
        "http://example.com/ads.txt",
        "https://",
        "https://example.com/a b",
        "file:///etc/hosts",
    ] {
        assert!(wrong.parse::<ListAddress>().is_err(), "{wrong:?}");
    }
}

#[test]
fn the_chosen_lists_are_in_a_file_next_to_the_rules() {
    let folder = std::env::temp_dir().join(format!("doorman-blocklists-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("doorman.blocklists");
    let subscriptions = Subscriptions::new(folder.join("doorman.rules"));
    let (ads, games): (ListAddress, ListAddress) =
        ("https://example.com/ads.txt".parse().unwrap(), "https://example.com/games.txt".parse().unwrap());
    assert_eq!(subscriptions.list().unwrap(), []);
    subscriptions.add(&ads).unwrap();
    subscriptions.add(&games).unwrap();
    subscriptions.add(&ads).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("{ads}\n{games}\n"));
    fs::write(&file, format!("# mine\n\n{games}\n{ads}\n")).unwrap();
    assert_eq!(subscriptions.list().unwrap(), [games.clone(), ads.clone()]);
    assert!(subscriptions.remove(&games).unwrap() && !subscriptions.remove(&games).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("# mine\n\n{ads}\n"));
    fs::write(&file, "ads.txt\n").unwrap();
    assert_eq!(subscriptions.list().unwrap_err().kind(), ErrorKind::InvalidData);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_state_of_a_list_is_one_line_with_tabs() {
    for line in [
        "https://example.com/ads.txt | 91974 | 2026-12-22 14:03:11 | -",
        "https://example.com/ads.txt | 0 | - | curl: (6) Could not resolve host: example.com",
    ] {
        let line = line.replace(" | ", "\t");
        assert_eq!(line.parse::<BlocklistStatus>().unwrap().to_string(), line);
    }
}
