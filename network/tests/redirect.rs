use std::net::SocketAddr;
use std::time::Instant;

use doorman_network::packet::Ends;
use doorman_network::redirect::Redirect;

fn ends(source: SocketAddr, destination: SocketAddr) -> Ends {
    Ends { source, destination }
}

#[test]
fn a_connection_goes_to_the_listener_and_back() {
    for (listener, guest, app, server) in [
        ("10.0.0.1:600", "10.0.0.2", "10.0.0.1:50000", "203.0.113.5:443"),
        ("[fd00::1]:600", "fd00::2", "[fd00::1]:50000", "[2001:db8::5]:443"),
    ] {
        let (listener, app, server) = (listener.parse().unwrap(), app.parse().unwrap(), server.parse().unwrap());
        let redirect = Redirect::new(listener, guest.parse().unwrap());
        let now = Instant::now();

        let there = redirect.new_ends(ends(app, server), true, now).unwrap();
        assert_eq!((there.source.ip(), there.destination), (guest.parse().unwrap(), listener));
        assert_eq!(redirect.new_ends(ends(app, server), false, now), Some(there), "the packets after the first");
        assert_eq!(redirect.new_ends(there.reversed(), false, now), Some(ends(server, app)), "the answers");
        assert_eq!(redirect.original(there.source), Some(ends(app, server)), "what the listener asks for");
    }
}

#[test]
fn packets_of_unknown_connections_go_nowhere() {
    let redirect = Redirect::new("10.0.0.1:600".parse().unwrap(), "10.0.0.2".parse().unwrap());
    let (app, server) = ("10.0.0.1:50000".parse().unwrap(), "203.0.113.5:443".parse().unwrap());
    assert_eq!(redirect.new_ends(ends(app, server), false, Instant::now()), None);
    let listener = "10.0.0.1:600".parse().unwrap();
    assert_eq!(redirect.new_ends(ends(listener, "10.0.0.2:7".parse().unwrap()), false, Instant::now()), None);
}

/// Anyone on this PC can connect to the listener itself. That has no original.
#[test]
fn only_redirected_connections_have_an_original() {
    let redirect = Redirect::new("10.0.0.1:600".parse().unwrap(), "10.0.0.2".parse().unwrap());
    let (app, server) = ("10.0.0.1:50000".parse().unwrap(), "203.0.113.5:443".parse().unwrap());
    let there = redirect.new_ends(ends(app, server), true, Instant::now()).unwrap();
    assert_eq!(redirect.original(SocketAddr::new(app.ip(), there.source.port())), None);
}

#[test]
fn some_packets_are_for_nobody() {
    let redirect = Redirect::new("10.0.0.1:600".parse().unwrap(), "10.0.0.2".parse().unwrap());
    let (app, listener) = ("10.0.0.1:50000".parse().unwrap(), "10.0.0.1:600".parse().unwrap());
    for nobody in ["10.0.0.2:9", "10.0.0.3:137"] {
        assert!(redirect.is_for_nobody(ends(app, nobody.parse().unwrap())), "Windows looks for others at {nobody}");
    }
    assert!(!redirect.is_for_nobody(ends(app, "203.0.113.5:9".parse().unwrap())));
    assert!(!redirect.is_for_nobody(ends(listener, "10.0.0.2:9".parse().unwrap())), "an answer to an app");
}
