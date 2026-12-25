use doorman::{Action, AppPath, Connection, Destination, Rule, Rules};

fn rule(text: &str) -> Rule {
    text.parse().unwrap()
}

fn connection(app: &str, host: Option<&str>, address: &str) -> Connection {
    Connection {
        app: app.parse().unwrap(),
        host: host.map(|host| host.parse().unwrap()),
        address: address.parse().unwrap(),
        is_call: false,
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
        "block * *tracker*.example.*",
        "block * 203.0.113.0/24",
        "block * 2001:db8::/32",
        "allow /usr/bin/curl *.example.com until restart",
        "block /Applications/Wait until quit *",
        "block /Applications/Google Chrome.app site:facebook.com",
        "allow /usr/bin/curl site:example.co.uk until restart",
        "block /Applications/WhatsApp.app calls",
        "allow /Applications/WhatsApp.app calls until 2026-12-22 18:00",
    ] {
        assert_eq!(rule(text).to_string(), text);
    }
}

/// With every host that the log and the menu put together under its name.
#[test]
fn a_rule_can_be_about_a_whole_site() {
    let facebook = rule("block * site:facebook.com");
    let includes = |host: &str| facebook.matches(&connection("/usr/bin/curl", Some(host), "157.240.1.35:443"));
    for host in ["www.facebook.com", "facebook.com", "static.xx.fbcdn.net"] {
        assert!(includes(host), "{host}");
    }
    for host in ["instagram.fcmb1-2.fna.fbcdn.net", "notfacebook.com", "www.facebook.com.evil.example"] {
        assert!(!includes(host), "{host}");
    }
    assert!(!facebook.matches(&connection("/usr/bin/curl", None, "157.240.1.35:443")), "that could be anything");
    assert_eq!(rule("block * site:static.xx.fbcdn.net"), facebook, "any of its hosts can stand for it");
    let other = rule("block * site:www.example.org");
    assert_eq!(other.to_string(), "block * site:example.org");
    assert!(other.matches(&connection("/usr/bin/curl", Some("a.b.example.org"), "203.0.113.7:443")));
}

/// Messages go on, wherever the calls of the same app go.
#[test]
fn a_rule_can_be_about_the_calls_of_an_app() {
    let app = "/Applications/WhatsApp.app/Contents/MacOS/WhatsApp";
    let to_server = connection(app, None, "203.0.113.7:3478");
    let calls = ["203.0.113.7:3478", "192.168.1.9:37145", "[2001:db8::7]:3478"]
        .map(|address| Connection { is_call: true, ..connection(app, None, address) });
    let block = rule("block /Applications/WhatsApp.app calls");
    assert!(calls.iter().all(|call| block.matches(call)));
    assert!(
        !block.matches(&to_server) && !block.matches(&connection(app, Some("web.whatsapp.com"), "203.0.113.7:443"))
    );
    assert!(!block.matches(&Connection { app: "/opt/game".parse().unwrap(), ..calls[0].clone() }));
    assert_eq!(block.destination, Destination::CALLS);

    let is_blocked = |rules: &str, connection: &Connection| {
        rules.parse::<Rules>().unwrap().decide(connection) == Some(Action::Block)
    };
    for others in ["allow * *", "allow /Applications/WhatsApp.app *", "allow * 192.168.0.0/16\nallow * 203.0.113.7"] {
        let rules = format!("{others}\n{block}");
        assert!(calls[..2].iter().all(|call| is_blocked(&rules, call)), "{rules}");
        assert!(!is_blocked(&rules, &to_server), "{rules}");
    }
    let only_calls = "block * *\nallow /Applications/WhatsApp.app calls";
    assert!(!is_blocked(only_calls, &calls[0]) && is_blocked(only_calls, &to_server));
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
        "block * calls", // that would stop a VPN and the Mac's clock too
        "block /usr/bin/curl calls:3478",
        "allow curl *",
        "allow /usr/bin/curl example.com:http",
        "allow /usr/bin/curl example.com:99999",
        "allow /usr/bin/curl video*fbcdn..net",
        "allow /usr/bin/curl 203.*.113.7",
        "allow /usr/bin/curl 203.0.113.0/33",
        "allow /usr/bin/curl 203.0.113.0/",
        "allow /usr/bin/curl 300.0.113.*",
        "allow /usr/bin/curl http://example.com",
        "allow /usr/bin/curl * until 18:00",
        "allow * * until quit",
        "allow /usr/bin/curl * until 2026-12-22",
        "allow /usr/bin/curl * until 2026-12-22 25:00",
        "allow /usr/bin/curl until 2026-12-22 18:00",
        "allow /usr/bin/curl site:",
        "allow /usr/bin/curl site:face*.com",
        "allow /usr/bin/curl site:facebook.com:443",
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
fn a_host_can_have_many_stars() {
    let matches = |pattern: &str, host: &str| {
        rule(&format!("block * {pattern}")).matches(&connection("/usr/bin/curl", Some(host), "1.2.3.4:443"))
    };
    for (pattern, host) in [
        ("*tracker*", "my-tracker-7.example.com"),
        ("*tracker*", "tracker"),
        ("ad*.example.*", "ads.example.org"),
        ("*-ads-*.example.com", "eu-ads-3.example.com"),
        ("a*b*c.example", "aXbXbc.example"),
        ("*example.com", "myexample.com"),
        ("ADS*.Example.com", "ads1.example.com"),
    ] {
        assert!(matches(pattern, host), "{pattern} {host}");
    }
    for (pattern, host) in [
        ("*tracker*", "traker.example.com"),
        ("ad*.example.*", "ads.example"),
        ("*-ads-*.example.com", "eu-ads.example.com"),
        ("a*b*c.example", "acb.example"),
        ("a*bc*c.example", "abc.example"),
    ] {
        assert!(!matches(pattern, host), "{pattern} {host}");
    }
}

#[test]
fn a_star_can_stand_for_programs() {
    let covers = |program: &str, app: &str| {
        rule(&format!("block {program} *")).matches(&connection(app, Some("example.com"), "1.2.3.4:443"))
    };
    let photoshop = "/Applications/Adobe Photoshop 2026/Adobe Photoshop 2026.app/Contents/MacOS/Adobe Photoshop 2026";
    for (program, app) in [
        ("/Applications/Adobe*", photoshop),
        ("/Applications/Adobe Photoshop*/Adobe Photoshop*.app", photoshop),
        ("/opt/homebrew/*/python3*", "/opt/homebrew/Cellar/python@3.14/3.14.2/bin/python3.14"),
        ("/Users/*/Downloads", "/Users/me/Downloads/tool"),
    ] {
        assert!(covers(program, app) && !covers(program, "/usr/bin/curl"), "{program}");
        assert_eq!(rule(&format!("block {program} *")).to_string(), format!("block {program} *"));
    }
}

#[test]
fn a_range_covers_many_addresses() {
    let covers = |range: &str, address: &str| {
        rule(&format!("block * {range}")).matches(&connection("/usr/bin/curl", None, address))
    };
    for (range, inside, outside) in [
        ("203.0.113.*", "203.0.113.255:443", "203.0.114.0:443"),
        ("203.0.*", "203.0.7.1:443", "203.1.0.0:443"),
        ("203.0.*.*", "203.0.7.1:443", "203.1.0.0:443"),
        ("10.*", "10.200.3.4:80", "11.0.0.1:80"),
        ("203.0.113.64/26", "203.0.113.127:443", "203.0.113.128:443"),
        ("2001:db8::/32", "[2001:db8:7::1]:443", "[2001:db9::1]:443"),
    ] {
        assert!(covers(range, inside) && !covers(range, outside), "{range}");
    }
    assert!(covers("0.0.0.0/0", "8.8.8.8:53") && !covers("0.0.0.0/0", "[::1]:53"), "IPv4 only");
    assert!(!covers("203.0.113.*:443", "203.0.113.7:80"));
    for (text, normal) in [
        ("203.0.113.*", "203.0.113.0/24"),
        ("203.0.113.7/24", "203.0.113.0/24"),
        ("203.0.113.*:443", "203.0.113.0/24:443"),
        ("203.0.113.0/24:443", "203.0.113.0/24:443"),
    ] {
        assert_eq!(rule(&format!("block * {text}")).to_string(), format!("block * {normal}"));
    }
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

/// Such as Claude Code. A rule for one version would end with the next update.
#[test]
fn an_app_can_have_a_file_for_each_version() {
    let app = |program: &str| {
        let bundle = program.parse::<AppPath>().unwrap().bundle();
        (bundle.to_string(), bundle.name().to_string())
    };
    let versions = "/Users/ada/.local/share/claude/versions";
    for program in [&format!("{versions}/2.1.355"), &format!("{versions}/2.2"), versions] {
        assert_eq!(app(program), (versions.to_string(), "claude".to_string()));
    }
    for (program, name) in [
        ("/opt/homebrew/Cellar/node/22.1.0/bin/node", "node"),
        ("/Users/ada/versions/tool", "tool"),
        ("/Users/ada/versions/7z", "7z"),
        ("/Users/ada/tools/2.1", "2.1"),
    ] {
        assert_eq!(app(program), (program.to_string(), name.to_string()));
    }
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
