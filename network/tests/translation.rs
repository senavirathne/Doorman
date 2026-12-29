use std::time::{Duration, Instant};

use doorman_network::packet::Ends;
use doorman_network::translation::Translation;

fn ends(source: &str, destination: &str) -> Ends {
    Ends { source: source.parse().unwrap(), destination: destination.parse().unwrap() }
}

#[test]
fn each_connection_gets_a_port_of_its_own() {
    let mut translation = Translation::default();
    let now = Instant::now();
    // An app can use one port for several servers.
    let connections = ["203.0.113.5:443", "203.0.113.5:80", "203.0.113.6:443"].map(|to| ends("10.0.0.1:50000", to));
    let ports = connections.map(|ends| translation.begin(ends, now).unwrap());
    assert!(ports[0] != ports[1] && ports[1] != ports[2] && ports[0] != ports[2], "{ports:?}");
    for (ends, port) in connections.into_iter().zip(ports) {
        assert_eq!(translation.port_of(ends), Some(port));
        assert_eq!(translation.ends_of(port), Some(ends));
        assert_ne!(port, 0);
    }
}

/// Windows looks into connections from some of the lower ports, because their numbers have a meaning.
#[test]
fn no_connection_gets_a_port_with_a_meaning() {
    let mut translation = Translation::default();
    let now = Instant::now();
    for number in 1..=u16::MAX {
        let ends = ends(&format!("10.0.0.1:{number}"), "203.0.113.5:443");
        let Some(port) = translation.begin(ends, now) else { break };
        assert!(port >= 10_000, "{port}");
    }
    assert!(translation.port_of(ends("10.0.0.1:50000", "203.0.113.5:443")).is_some(), "there are enough");
}

/// If the first packet gets no answer in time, the app sends it again.
#[test]
fn a_repeated_first_packet_keeps_the_port() {
    let mut translation = Translation::default();
    let (now, ends) = (Instant::now(), ends("10.0.0.1:50000", "203.0.113.5:443"));
    let port = translation.begin(ends, now);
    assert_eq!(translation.begin(ends, now + Duration::from_secs(1)), port);
}

#[test]
fn an_unknown_connection_has_no_port() {
    let translation = Translation::default();
    assert_eq!(translation.port_of(ends("10.0.0.1:50000", "203.0.113.5:443")), None);
    assert_eq!(translation.ends_of(4), None);
}

/// The last packets of a connection can come late, and Windows doesn't accept a new one from the same port for a while.
#[test]
fn the_port_of_a_closed_connection_rests() {
    let mut translation = Translation::default();
    let (now, first) = (Instant::now(), ends("10.0.0.1:50000", "203.0.113.5:443"));
    let port = translation.begin(first, now).unwrap();
    translation.end(port, now);
    assert_eq!(translation.port_of(first), Some(port), "late packets still arrive");
    assert_eq!(translation.ends_of(port), Some(first));

    let mut ports = Vec::new();
    for number in 1..=u16::MAX {
        let ends = ends(&format!("10.0.0.2:{number}"), "203.0.113.5:443");
        ports.extend(translation.begin(ends, now));
    }
    assert!(!ports.contains(&port));
    let another = ends("10.0.0.3:1", "203.0.113.5:443");
    assert_eq!(translation.begin(another, now + Duration::from_secs(60)), None, "all are in use");
    assert_eq!(translation.begin(another, now + Duration::from_secs(301)), Some(port));
    assert_eq!(translation.port_of(first), None);
    assert_eq!(translation.ends_of(port), Some(another));
}

/// An app that closes a connection can use its port for the same server again.
#[test]
fn a_new_connection_with_the_same_ends_gets_another_port() {
    let mut translation = Translation::default();
    let (now, ends) = (Instant::now(), ends("10.0.0.1:50000", "203.0.113.5:443"));
    let before = translation.begin(ends, now).unwrap();
    translation.end(before, now);
    let after = translation.begin(ends, now + Duration::from_secs(1)).unwrap();
    assert_ne!(before, after);
    assert_eq!(translation.port_of(ends), Some(after));
    translation.end(before, now); // once more, by mistake
    assert_eq!(translation.port_of(ends), Some(after));
}
