//! The rules for devices nearby, for Windows' own filter. It has to give the same answers as the rules themselves.

use std::net::SocketAddr;

use doorman::{Action, AppPath, Connection, NearbyRule, Range, Rules};

const WHATSAPP: &str =
    r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_2.2450.6.0_x64__cv1g1gvanyjgm\WhatsApp.exe";
const CURL: &str = r"C:\Windows\System32\curl.exe";
const SERVICES: &str = r"C:\Windows\System32\svchost.exe";
const FIREFOX: &str = r"C:\Program Files\Mozilla Firefox\firefox.exe";

fn programs() -> Vec<AppPath> {
    [WHATSAPP, CURL, SERVICES, FIREFOX].map(|path| path.parse().unwrap()).to_vec()
}

fn nearby(rules: &str) -> Vec<NearbyRule> {
    rules.parse::<Rules>().unwrap().nearby(&programs(), &[])
}

/// What the filter says, as Windows goes through it.
fn decide(rules: &[NearbyRule], app: &AppPath, address: SocketAddr, is_udp: bool) -> Option<Action> {
    let fits = |rule: &&NearbyRule| {
        rule.programs.as_ref().is_none_or(|programs| programs.contains(app))
            && rule.range.is_none_or(|range: Range| range.contains(address.ip()))
            && rule.port.is_none_or(|port| port == address.port())
            && (is_udp || !rule.is_for_calls)
    };
    rules.iter().find(fits).map(|rule| rule.action)
}

#[test]
fn the_filter_gives_the_same_answers_as_the_rules() {
    let own = r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_9.9.9.9_x64__cv1g1gvanyjgm";
    let lines = [
        "allow * *".to_string(),
        format!("block {own} *"),
        format!("block {own} calls"),
        format!("allow {own} calls"),
        format!("allow {own} 192.168.1.20"),
        "block * 192.168.1.0/24".to_string(),
        "allow * 192.168.1.20:80".to_string(),
        "block * *:22".to_string(),
        "block * fd00::/8".to_string(),
        format!("allow {FIREFOX} *"),
        r"block C:\Windows\System32\cu* *".to_string(),
        "block * *.example.com".to_string(),
        format!("block {FIREFOX} 203.0.113.7"),
    ];
    let addresses =
        ["192.168.1.20:80", "192.168.1.20:22", "192.168.1.7:80", "10.0.0.5:22", "10.0.0.5:9100", "[fd00::7]:80"];
    let mut compared = 0;
    for chosen in 0..1_u32 << lines.len() {
        if chosen.count_ones() > 4 {
            continue;
        }
        let text: String = lines
            .iter()
            .enumerate()
            .filter(|(at, _)| chosen >> at & 1 == 1)
            .map(|(_, line)| format!("{line}\n"))
            .collect();
        let rules: Rules = text.parse().unwrap();
        let filter = rules.nearby(&programs(), &[]);
        for app in programs() {
            for address in addresses.map(|address| address.parse().unwrap()) {
                for is_call in [true, false] {
                    let connection = Connection { app: app.clone(), host: None, address, is_call };
                    let blocks = |action: Option<Action>| action == Some(Action::Block);
                    let (expected, found) = (rules.decide(&connection), decide(&filter, &app, address, is_call));
                    assert_eq!(blocks(found), blocks(expected), "{app} at {address}, call: {is_call}, with\n{text}");
                    compared += 1;
                }
            }
        }
    }
    assert!(compared > 50_000, "{compared}");
}

/// Most people block no device nearby. Then Windows has nothing to do.
#[test]
fn without_a_block_there_is_no_filter() {
    assert_eq!(nearby("allow * *\n"), []);
    assert_eq!(nearby(&format!("allow * *\nallow {CURL} 192.168.1.20\nblock * *.example.com\n")), []);
    assert_eq!(nearby("allow * *\nblock C:\\Other.exe *\n"), [], "that program doesn't run");
}

/// As on a Mac: an allow list often lacks them.
#[test]
fn an_allow_list_leaves_the_calls_of_windows_itself_alone() {
    let rules = nearby(&format!("block * *\nallow {FIREFOX} *\n"));
    let printer: SocketAddr = "192.168.1.30:5353".parse().unwrap();
    let decide = |path: &str, is_udp| decide(&rules, &path.parse().unwrap(), printer, is_udp);
    assert_eq!((decide(SERVICES, true), decide(SERVICES, false)), (Some(Action::Allow), Some(Action::Block)));
    assert_eq!((decide(FIREFOX, true), decide(WHATSAPP, true)), (Some(Action::Allow), Some(Action::Block)));

    let rules = nearby(&format!("block * *\nblock {SERVICES} *\n"));
    let address = "192.168.1.30:5353".parse().unwrap();
    assert_eq!(
        self::decide(&rules, &SERVICES.parse().unwrap(), address, true),
        Some(Action::Block),
        "someone wants it"
    );
}

/// A rule comes before the list if it names the program or an address.
#[test]
fn a_blocklist_can_be_about_a_program() {
    let decide = |rules: &str| {
        let rules = rules.parse::<Rules>().unwrap().nearby(&programs(), &[CURL.parse().unwrap()]);
        let at = |path: &str| decide(&rules, &path.parse().unwrap(), "192.168.1.30:80".parse().unwrap(), false);
        (at(CURL), at(FIREFOX))
    };
    assert_eq!(decide("allow * *\n"), (Some(Action::Block), None));
    assert_eq!(decide(&format!("allow * *\nallow {CURL} *\n")).0, Some(Action::Allow));
    assert_eq!(decide("allow * *\nallow * 192.168.1.30\n").0, Some(Action::Allow));
}
