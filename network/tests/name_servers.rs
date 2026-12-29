use std::net::{IpAddr, SocketAddr};

use doorman_network::name_servers::NameServers;

fn servers(texts: &[&str]) -> Vec<SocketAddr> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

fn instead_of(names: &NameServers, destination: &str) -> Option<String> {
    names.instead_of(destination.parse().unwrap()).map(|server| server.to_string())
}

const HOME: &str = "192.168.1.1:53";
const WORK: &str = "10.7.0.1:53";
const COMPANY_VPN: &str = "10.20.0.53:53";

/// After a change of network, Windows still asks the server of the old one for a while. It can't be reached any more.
#[test]
fn a_question_for_the_old_network_goes_to_the_new_one() {
    let mut names = NameServers::default();
    names.change(servers(&[HOME, "[fd01::1]:53"]), &servers(&[HOME, "[fd01::1]:53"]));
    assert_eq!(instead_of(&names, HOME), None);
    names.change(servers(&[WORK, "10.7.0.2:53"]), &servers(&[WORK, "10.7.0.2:53"]));
    assert_eq!(instead_of(&names, HOME).as_deref(), Some(WORK));
    assert_eq!(instead_of(&names, "[fd01::1]:53").as_deref(), Some(WORK));
    assert_eq!(instead_of(&names, "10.7.0.2:53"), None);
    names.change(servers(&[HOME]), &servers(&[HOME]));
    assert_eq!(instead_of(&names, HOME), None);
    assert_eq!(instead_of(&names, WORK).as_deref(), Some(HOME));
}

/// Windows asks the servers of all adapters, also of those that aren't the way to the internet.
#[test]
fn the_server_of_another_adapter_counts_as_long_as_the_adapter_is_there() {
    let mut names = NameServers::default();
    names.change(servers(&[HOME]), &servers(&[HOME, COMPANY_VPN]));
    assert_eq!(instead_of(&names, COMPANY_VPN), None);
    names.change(servers(&[HOME]), &servers(&[HOME]));
    assert_eq!(instead_of(&names, COMPANY_VPN).as_deref(), Some(HOME));
}

#[test]
fn a_question_that_an_app_asks_by_itself_stays_as_it_is() {
    let mut names = NameServers::default();
    names.change(servers(&[HOME]), &servers(&[HOME]));
    names.change(servers(&[WORK]), &servers(&[WORK]));
    assert_eq!(instead_of(&names, "9.9.9.9:53"), None);
    assert_eq!(instead_of(&names, "192.168.1.1:443"), None, "this isn't a question");
}

/// Windows learns the servers of a new network a moment after its routes. Until then, there is nobody better to ask.
#[test]
fn a_network_without_servers_changes_nothing() {
    let mut names = NameServers::default();
    names.change(servers(&[HOME]), &servers(&[HOME]));
    names.change(Vec::new(), &[]);
    assert_eq!(names.now(), servers(&[HOME]));
}

/// Many routers have such an address. It only counts on their own cable, which the number at its end stands for.
#[test]
fn a_server_that_only_counts_on_its_cable_is_asked_there() {
    let mut names = NameServers::default();
    names.change(servers(&["[fe80::1%5]:53"]), &servers(&["[fe80::1%5]:53"]));
    assert_eq!(instead_of(&names, "[fe80::1]:53").as_deref(), Some("[fe80::1%5]:53"));
    assert_eq!(names.present(), ["fe80::1".parse::<IpAddr>().unwrap()]);
}

/// Windows would ask this one first on Doorman's adapter, and it's the one that is most often out of reach.
#[test]
fn a_server_that_only_counts_on_its_cable_is_the_last_choice() {
    let mut names = NameServers::default();
    let all = servers(&["[fe80::1%5]:53", HOME]);
    names.change(all.clone(), &all);
    assert_eq!(names.now(), servers(&[HOME]));
    assert_eq!(instead_of(&names, HOME), None);
    assert_eq!(instead_of(&names, "[fe80::1]:53").as_deref(), Some(HOME));
}
