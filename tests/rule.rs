use doorman::{Action, AppPath, Connection, Destination, Rule};

fn rule(text: &str) -> Rule {
    text.parse().unwrap()
}

fn connection(app: &str, host: Option<&str>, address: &str) -> Connection {
    Connection {
        app: app.parse().unwrap(),
        host: host.map(|host| host.parse().unwrap()),
        address: address.parse().unwrap(),
    }
}

#[test]
fn reads_and_writes_one_line() {
    for text in [
        "allow /usr/bin/curl example.com:443",
        "block /Applications/Google Chrome.app *.doubleclick.net",
        "block * *",
        "allow * *:443",
        "allow /usr/bin/ssh 192.168.1.10:22",
        "allow /usr/bin/ssh 2606:4700::1111",
        "allow /usr/bin/ssh [2606:4700::1111]:22",
        "allow /usr/bin/curl example.com:443 until 2026-12-22 18:00",
        "block /Applications/Wait until dark.app *",
        "block /Applications/Wait until dark.app * until 2026-12-22 18:00",
        "allow /usr/bin/curl * until quit",
        "block * video*.fbcdn.net",
        "block * ads*.example.com:443",
        "allow /usr/bin/curl *.example.com until restart",
        "block /Applications/Wait until quit *",
    ] {
        assert_eq!(rule(text).to_string(), text);
    }
}

#[test]
fn ignores_case_in_hosts() {
    assert_eq!(rule("allow * Example.COM").to_string(), "allow * example.com");
}

#[test]
fn rejects_lines_it_does_not_understand() {
    for text in [
        "",
        "allow",
        "allow /usr/bin/curl",
        "permit /usr/bin/curl *",
        "allow curl *",
        "allow /usr/bin/curl example.com:http",
        "allow /usr/bin/curl example.com:99999",
        "allow /usr/bin/curl a*b*.example.com",
        "allow /usr/bin/curl *example",
        "allow /usr/bin/curl video*",
        "allow /usr/bin/curl video*fbcdn..net",
        "allow /usr/bin/curl http://example.com",
        "allow /usr/bin/curl * until 18:00",
        "allow * * until quit",
        "allow /usr/bin/curl * until 2026-12-22",
        "allow /usr/bin/curl * until 2026-12-22 25:00",
        "allow /usr/bin/curl until 2026-12-22 18:00",
    ] {
        assert!(text.parse::<Rule>().is_err(), "{text:?}");
    }
}

#[test]
fn matches_the_program() {
    let curl = connection("/usr/bin/curl", None, "93.184.216.34:443");
    assert!(rule("block /usr/bin/curl *").matches(&curl));
    assert!(rule("block * *").matches(&curl));
    assert!(!rule("block /usr/bin/cur *").matches(&curl));
    assert!(!rule("block /usr/bin/wget *").matches(&curl));
}

#[test]
fn matches_everything_inside_an_app_or_folder() {
    let helper = "/Applications/Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper";
    let helper = connection(helper, None, "93.184.216.34:443");
    assert!(rule("block /Applications/Chrome.app *").matches(&helper));
    assert!(rule("block /Applications *").matches(&helper));
    assert!(!rule("block /Applications/Chrome *").matches(&helper));
}

#[test]
fn matches_the_host_name() {
    let cdn = connection("/usr/bin/curl", Some("cdn.example.com"), "93.184.216.34:443");
    assert!(rule("block * cdn.example.com").matches(&cdn));
    assert!(rule("block * *.example.com").matches(&cdn));
    assert!(!rule("block * example.com").matches(&cdn));
    assert!(!rule("block * *.ample.com").matches(&cdn));
}

/// Some sites have hosts for their videos, and others for everything else.
#[test]
fn a_star_can_stand_for_the_middle_of_a_host() {
    let matches =
        |host: &str| rule("block * video*.fbcdn.net").matches(&connection("/usr/bin/curl", Some(host), "1.2.3.4:443"));
    for host in ["video.fmnl17-8.fna.fbcdn.net", "video-lhr8-1.xx.fbcdn.net", "video.fbcdn.net"] {
        assert!(matches(host), "{host}");
    }
    for host in ["scontent.xx.fbcdn.net", "fbcdn.net", "myvideo.fbcdn.net", "video.fbcdn.net.example.com", "video"] {
        assert!(!matches(host), "{host}");
    }
    let short =
        |host: &str| rule("block * aa*aa.example").matches(&connection("/usr/bin/curl", Some(host), "1.2.3.4:443"));
    assert!(short("aaaa.example") && !short("aaa.example"), "the two parts can't overlap");
}

#[test]
fn a_domain_includes_its_own_name() {
    let example = connection("/usr/bin/curl", Some("example.com"), "93.184.216.34:443");
    assert!(rule("block * *.example.com").matches(&example));
}

#[test]
fn matches_the_address_even_when_the_host_is_known() {
    let example = connection("/usr/bin/curl", Some("example.com"), "93.184.216.34:443");
    assert!(rule("block * 93.184.216.34").matches(&example));
    assert!(!rule("block * 93.184.216.35").matches(&example));
}

#[test]
fn matches_the_port() {
    let https = connection("/usr/bin/curl", Some("example.com"), "93.184.216.34:443");
    assert!(rule("block * example.com:443").matches(&https));
    assert!(rule("block * *:443").matches(&https));
    assert!(!rule("block * example.com:80").matches(&https));
}

#[test]
fn an_app_is_the_outermost_bundle_or_the_program_itself() {
    let bundle = |program: &str| program.parse::<AppPath>().unwrap().bundle().to_string();
    assert_eq!(bundle("/usr/bin/curl"), "/usr/bin/curl");
    assert_eq!(
        bundle("/Applications/Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper"),
        "/Applications/Chrome.app"
    );
}

#[test]
fn an_app_goes_by_the_name_of_its_bundle() {
    let name = |program: &str| program.parse::<AppPath>().unwrap().name().to_string();
    assert_eq!(name("/usr/bin/curl"), "curl");
    assert_eq!(name("/Applications/Google Chrome.app"), "Google Chrome");
    assert_eq!(
        name("/Applications/Google Chrome.app/Contents/Helpers/Helper.app/Contents/MacOS/Helper"),
        "Google Chrome"
    );
}

/// The shell completes an app's name with a slash, since a bundle is a folder.
#[test]
fn a_slash_at_the_end_of_an_app_is_ignored() {
    assert_eq!(rule("block /Applications/Chrome.app/ *"), rule("block /Applications/Chrome.app *"));
}

/// A path can hold a line break, and a rule is one line of a file that only root may change.
#[test]
fn an_app_cannot_smuggle_in_a_second_rule() {
    assert!("/tmp/x\nallow * *".parse::<AppPath>().is_err());
}

#[test]
fn a_destination_names_the_host_when_it_is_known() {
    let named = connection("/usr/bin/curl", Some("example.com"), "93.184.216.34:443");
    assert_eq!(Destination::of(&named).to_string(), "example.com:443");
    assert_eq!(Destination::of(&Connection { host: None, ..named }).to_string(), "93.184.216.34:443");
}

#[test]
fn block_outranks_allow() {
    assert!(Action::Block > Action::Allow);
}
