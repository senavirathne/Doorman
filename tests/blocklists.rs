//! Public lists of hosts that serve ads, track people or spread malware.

use std::fs;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::PathBuf;

use doorman::{
    Blocklist, BlocklistStatus, Connection, Destination, Host, ListAddress, ListName, ListSource, ListsInUse, OwnList,
    OwnLists,
};

/// Whether a public list has something against a host.
fn covers(list: &str, host: &str) -> bool {
    let connection = format!("/usr/bin/curl\t{host}\t198.51.100.1:443").parse().unwrap();
    Blocklist::from(list).find(&connection, None).is_some()
}

/// Whether a list of one's own has something against a program's connection. The place is a host or an address, with a port if
/// that isn't 443. A request is the web address without its host.
fn is_on(list: &str, app: &str, place: &str, request: Option<&str>) -> bool {
    let Destination { host, port } = place.parse().unwrap();
    let port = port.unwrap_or(443);
    let (host, address) = match host {
        Host::Name(name) => (Some(name), SocketAddr::from(([198, 51, 100, 1], port))),
        Host::Address(address) => (None, SocketAddr::new(address, port)),
        _ => panic!("{place}"),
    };
    let connection = Connection { app: app.parse().unwrap(), host, address };
    OwnList::from(list).entries().find(&connection, request).is_some()
}

/// Everything that someone, or an AI, can write in a list.
#[test]
fn an_entry_can_be_about_many_things() {
    let curl = "/usr/bin/curl";
    for (line, covered, others) in [
        ("example.com", &["example.com", "a.b.example.com"][..], &["myexample.com", "203.0.113.7"][..]),
        ("*.example.com", &["example.com", "a.example.com"], &["example.org"]),
        ("ads*.example.com", &["ads.example.com", "ads-7.eu.example.com"], &["www.example.com"]),
        ("*tracker*", &["my-tracker.example.com"], &["example.com", "203.0.113.7"]),
        ("*.zip", &["virus.zip"], &["zip.example.com"]),
        ("203.0.113.7", &["203.0.113.7", "203.0.113.7:80"], &["203.0.113.8"]),
        ("203.0.113.*", &["203.0.113.8"], &["203.0.114.8"]),
        ("203.0.113.0/24", &["203.0.113.8"], &["203.0.114.8"]),
        ("2001:db8::/32", &["2001:db8::7"], &["2001:db9::7"]),
        ("example.com:8080", &["example.com:8080"], &["example.com"]),
        ("example.com:*", &["example.com:8080", "example.com"], &["example.org"]),
        ("*:25", &["example.com:25", "203.0.113.7:25"], &["example.com"]),
        ("https://example.com/", &["example.com", "www.example.com:80"], &["example.org"]),
        ("https://example.com", &["example.com"], &["example.org"]),
        ("http://example.com/*", &["example.com"], &["example.org"]),
        ("||ads.example.com^", &["ads.example.com", "x.ads.example.com"], &["example.com"]),
        ("0.0.0.0 ads.example.com", &["ads.example.com"], &["x.ads.example.com"]),
        ("1.10.16.0/20 ; SBL256894", &["1.10.17.3"], &["1.10.32.1"]),
        ("block * example.com", &["example.com"], &["example.org"]),
        ("- `example.com`", &["example.com"], &["example.org"]),
    ] {
        for place in covered {
            assert!(is_on(line, curl, place, None), "{line} covers {place}");
        }
        for place in others {
            assert!(!is_on(line, curl, place, None), "{line} doesn't cover {place}");
        }
    }
}

/// Only plain HTTP shows which web address an app wants.
#[test]
fn an_entry_can_be_about_a_web_address() {
    for line in ["http://example.com/ads/*", "example.com/ads/*", "*://example.com/ads/*"] {
        let covers = |place, request| is_on(line, "/usr/bin/curl", place, request);
        assert!(covers("example.com:80", Some("/ads/banner.js?id=7")) && covers("www.example.com:80", Some("/ads/")));
        assert!(!covers("example.com:80", Some("/news/ads/")) && !covers("example.org:80", Some("/ads/")));
        assert!(!covers("example.com", None), "{line} says nothing about HTTPS");
    }
    let track = |request| is_on("http://example.com/track", "/usr/bin/curl", "example.com:80", Some(request));
    assert!(track("/track") && track("/track?id=7") && !track("/tracks"));
    let query = |request| is_on("http://*/*?*utm_id=*", "/usr/bin/curl", "example.com:80", Some(request));
    assert!(query("/page?a=1&utm_id=7") && !query("/page?a=1"));
}

#[test]
fn an_entry_can_be_about_a_program() {
    let chrome = "/Applications/Google Chrome.app";
    let helper = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    for line in [format!("{chrome} *"), chrome.to_string(), format!("block {chrome} *")] {
        assert!(is_on(&line, helper, "example.com", None) && is_on(&line, helper, "203.0.113.7", None), "{line}");
        assert!(!is_on(&line, "/usr/bin/curl", "example.com", None), "{line}");
    }
    let line = format!("{chrome} *.example.com");
    assert!(is_on(&line, helper, "ads.example.com", None) && !is_on(&line, helper, "example.org", None));
    assert!(!is_on(&line, "/usr/bin/curl", "ads.example.com", None));
    assert!(is_on("/usr/local/bin/updater", "/usr/local/bin/updater", "example.com", None), "one word is enough");
}

/// Rather than guess what such a line means, Doorman says why it can't use it.
#[test]
fn says_what_is_wrong_with_a_line() {
    let mistake = |line: &str| OwnList::from(line).mistakes.first().map(|(.., mistake)| mistake.to_string());
    for line in ["*", "*.*", "**", "http://*/*", "* *", "0.0.0.0/0", "::/0"] {
        assert_eq!(mistake(line).as_deref(), Some("This would block every connection."), "{line}");
    }
    let hidden = "HTTPS hides everything after the host. To block the whole site, write example.com.";
    assert_eq!(mistake("https://example.com/ads/*").as_deref(), Some(hidden));
    for line in [
        "Here is your list:",
        "ads",
        "localhost",
        "e.g.",
        "v1.0",
        "example.com and example.org",
        "example.com##.banner",
        "||example.com^$third-party",
        "203.*.113.7",
        "ftp://example.com/file",
        "https:///ads",
    ] {
        assert_eq!(mistake(line).as_deref(), Some("Doorman doesn’t understand this."), "{line}");
    }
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

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("doorman-blocklists-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn the_lists_in_use_are_in_a_file_next_to_the_rules() {
    let folder = Folder::new("in-use");
    let file = folder.0.join("doorman.blocklists");
    let lists = ListsInUse::new(folder.0.join("doorman.rules"));
    let [ads, mine] = ["https://example.com/ads.txt", "My ads"].map(|source| source.parse::<ListSource>().unwrap());
    assert!(matches!((&ads, &mine), (ListSource::Address(_), ListSource::Own(_))));
    assert_eq!(lists.list().unwrap(), []);
    lists.add(&ads).unwrap();
    lists.add(&mine).unwrap();
    lists.add(&ads).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("{ads}\n{mine}\n"));
    fs::write(&file, format!("# mine\n\n{mine}\n{ads}\n")).unwrap();
    assert_eq!(lists.list().unwrap(), [mine.clone(), ads.clone()]);
    assert!(lists.remove(&mine).unwrap() && !lists.remove(&mine).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("# mine\n\n{ads}\n"));
    assert!(lists.remove(&ads).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("# mine\n\n# {ads}\n"), "a public list is only off");
    assert_eq!((lists.list().unwrap(), lists.known().unwrap()), (vec![], vec![(ads.clone(), false)]));
    lists.add(&ads).unwrap();
    assert_eq!(lists.known().unwrap(), [(ads.clone(), true)]);
    assert!(lists.forget(&ads).unwrap() && !lists.forget(&ads).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), "# mine\n\n");
    fs::write(&file, "http://example.com/ads.txt\n").unwrap();
    assert_eq!(lists.list().unwrap_err().kind(), ErrorKind::InvalidData);
}

#[test]
fn an_imported_list_has_a_file() {
    let folder = Folder::new("own");
    let lists = OwnLists::new(folder.0.join("doorman.rules"));
    let name: ListName = "My ads".parse().unwrap();
    assert_eq!((lists.names().unwrap(), lists.read(&name).unwrap_err().kind()), (vec![], ErrorKind::NotFound));
    lists.save(&name, "# Name: Ads\nads.com\nnonsense\n".into()).unwrap();
    lists.save(&"Older".parse().unwrap(), "example.com\n".into()).unwrap();
    assert_eq!(lists.names().unwrap(), [name.clone(), "Older".parse().unwrap()]);
    let file = folder.0.join("doorman.lists/My ads.txt");
    assert_eq!(fs::read_to_string(&file).unwrap(), "# Name: My ads\nads.com\n", "with the name of the file");
    lists.delete(&name).unwrap();
    assert!(!file.exists() && !lists.delete(&name).unwrap());
    for wrong in ["", "a/b", ".hidden", "# mine", "a\nb"] {
        assert!(wrong.parse::<ListName>().is_err(), "{wrong:?}");
    }
}

#[test]
fn the_state_of_a_list_is_one_line_with_tabs() {
    for line in [
        "https://example.com/ads.txt | 91974 | 2026-12-22 14:03:11 | -",
        "https://example.com/ads.txt | 0 | - | curl: (6) Could not resolve host: example.com",
        "My ads | 12 | - | -",
    ] {
        let line = line.replace(" | ", "\t");
        assert_eq!(line.parse::<BlocklistStatus>().unwrap().to_string(), line);
    }
}
