use std::net::{IpAddr, SocketAddr};

use doorman_trial::name_servers::NameServers;

fn addresses(texts: &[&str]) -> Vec<IpAddr> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

fn instead_of(servers: &NameServers, destination: &str) -> Option<String> {
    servers.instead_of(destination.parse::<SocketAddr>().unwrap()).map(|server| server.to_string())
}

/// After a change of network, Windows still asks the server of the old one for a while. It can't be reached any more.
#[test]
fn a_question_for_the_old_network_goes_to_the_new_one() {
    let mut servers = NameServers::default();
    assert!(servers.change(addresses(&["192.168.1.1", "fd01::1"])));
    assert_eq!(instead_of(&servers, "192.168.1.1:53"), None);
    assert!(servers.change(addresses(&["10.7.0.1", "10.7.0.2"])));
    assert_eq!(instead_of(&servers, "192.168.1.1:53").as_deref(), Some("10.7.0.1:53"));
    assert_eq!(instead_of(&servers, "[fd01::1]:53").as_deref(), Some("10.7.0.1:53"));
    assert_eq!(instead_of(&servers, "10.7.0.2:53"), None);
}

#[test]
fn a_question_that_an_app_asks_by_itself_stays_as_it_is() {
    let mut servers = NameServers::default();
    servers.change(addresses(&["192.168.1.1"]));
    servers.change(addresses(&["10.7.0.1"]));
    assert_eq!(instead_of(&servers, "9.9.9.9:53"), None);
    assert_eq!(instead_of(&servers, "192.168.1.1:443"), None, "this isn't a question");
}

#[test]
fn back_in_the_old_network_its_server_is_the_right_one_again() {
    let mut servers = NameServers::default();
    servers.change(addresses(&["192.168.1.1"]));
    servers.change(addresses(&["10.7.0.1"]));
    assert!(servers.change(addresses(&["192.168.1.1"])));
    assert_eq!(instead_of(&servers, "192.168.1.1:53"), None);
    assert_eq!(instead_of(&servers, "10.7.0.1:53").as_deref(), Some("192.168.1.1:53"));
}

/// Windows learns the servers of a new network a moment after its routes. Until then, there is nobody better to ask.
#[test]
fn a_network_without_servers_changes_nothing() {
    let mut servers = NameServers::default();
    servers.change(addresses(&["192.168.1.1"]));
    assert!(!servers.change(Vec::new()));
    assert!(!servers.change(addresses(&["192.168.1.1"])));
    assert_eq!(servers.now(), addresses(&["192.168.1.1"]));
    assert_eq!(instead_of(&servers, "192.168.1.1:53"), None);
}
