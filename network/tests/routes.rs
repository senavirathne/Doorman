use std::net::IpAddr;

use doorman_network::routes::{
    Prefix, Route, Way, exits, last_resort, lead_back, on_their_own, own_networks, single_devices, to_cover,
    way_only_to, way_outside, way_to, ways_out,
};

const DOORMAN: u32 = 9;
const ETHERNET: u32 = 4;
const WIFI: u32 = 5;
const VPN: u32 = 7;

fn route(prefix: &str, interface: u32, metric: u32) -> Route {
    let prefix = prefix.parse().unwrap();
    Route { prefix, interface, metric, is_own_network: false, is_ignored: false, forwards: false, router: None }
}

fn prefixes(texts: &[&str]) -> Vec<Prefix> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

fn way(routes: &[Route], address: &str) -> Option<u32> {
    way_to(routes, address.parse().unwrap())
}

#[test]
fn a_prefix_is_read_and_written() {
    for text in ["0.0.0.0/0", "198.18.0.0/15", "10.0.0.1/32", "::/0", "2001:db8::/32", "fd00::1/128"] {
        assert_eq!(text.parse::<Prefix>().unwrap().to_string(), text);
    }
    for text in ["", "10.0.0.0", "10.0.0.0/33", "::/129", "10.0.0.1/8", "x/8", "10.0.0.0/-1"] {
        assert!(text.parse::<Prefix>().is_err(), "{text}");
    }
}

#[test]
fn the_most_exact_route_wins_and_then_the_lowest_metric() {
    let routes = [
        route("0.0.0.0/0", ETHERNET, 25),
        route("0.0.0.0/0", WIFI, 50),
        route("192.168.1.0/24", WIFI, 300),
        route("::/0", WIFI, 50),
    ];
    assert_eq!(way(&routes, "203.0.113.5"), Some(ETHERNET));
    assert_eq!(way(&routes, "192.168.1.7"), Some(WIFI));
    assert_eq!(way(&routes, "2001:db8::5"), Some(WIFI));
    assert_eq!(way(&routes[..3], "2001:db8::5"), None);
}

/// Doorman's own connections go through a VPN if the other apps' would.
#[test]
fn a_vpn_is_a_way_like_any_other() {
    let ethernet = route("0.0.0.0/0", ETHERNET, 25);
    let whole = [ethernet, route("0.0.0.0/1", VPN, 5), route("128.0.0.0/1", VPN, 5)];
    assert_eq!((way(&whole, "8.8.8.8"), way(&whole, "203.0.113.5")), (Some(VPN), Some(VPN)));
    let company_only = [ethernet, route("10.20.0.0/16", VPN, 5)];
    assert_eq!((way(&company_only, "8.8.8.8"), way(&company_only, "10.20.3.4")), (Some(ETHERNET), Some(VPN)));
}

/// More exact routes win, whatever their metric. So half of a route, twice, takes the place of the whole.
#[test]
fn doorman_covers_the_routes_of_the_other_adapters() {
    let routes = [route("0.0.0.0/0", ETHERNET, 25), route("::/0", ETHERNET, 25), route("10.20.0.0/16", VPN, 5)];
    let expected = ["0.0.0.0/1", "128.0.0.0/1", "10.20.0.0/17", "10.20.128.0/17", "::/1", "8000::/1"];
    assert_eq!(to_cover(&routes), prefixes(&expected));
    let covered: Vec<Route> = to_cover(&routes)
        .into_iter()
        .map(|prefix| route(&prefix.to_string(), DOORMAN, 0))
        .chain(routes.iter().copied())
        .collect();
    for address in ["8.8.8.8", "203.0.113.5", "10.20.3.4", "10.20.200.4", "2001:db8::5", "fd00::1"] {
        assert_eq!(way(&covered, address), Some(DOORMAN), "{address}");
    }
}

/// Without a route for IPv6, apps have to see that there is no IPv6.
#[test]
fn doorman_offers_no_way_that_nobody_has() {
    assert_eq!(to_cover(&[route("0.0.0.0/0", ETHERNET, 25)]), prefixes(&["0.0.0.0/1", "128.0.0.0/1"]));
    assert!(to_cover(&[]).is_empty());
}

/// Such as from a VPN that only leads to one server of a company. There are no halves of it, but Doorman's metric is lower.
#[test]
fn a_route_to_one_address_is_covered_by_itself() {
    let routes = [route("0.0.0.0/0", ETHERNET, 25), route("10.20.0.9/32", VPN, 5)];
    assert_eq!(to_cover(&routes), prefixes(&["0.0.0.0/1", "128.0.0.0/1", "10.20.0.9/32"]));
    let doorman = Route { interface: DOORMAN, metric: 0, ..routes[1] };
    assert_eq!(way(&[routes[0], routes[1], doorman], "10.20.0.9"), Some(DOORMAN));
    assert_eq!(to_cover(&[route("2001:db8:1::7/128", VPN, 5)]), prefixes(&["2001:db8:1::7/128"]));
}

/// Programs make such a route to the server of a VPN, so that its packets don't go into the VPN again. Doorman has to stay
/// out of its way, too.
#[test]
fn a_route_to_one_address_over_a_router_stays_as_it_is() {
    let router = Some("192.168.1.1".parse().unwrap());
    let whole = Route { router, ..route("0.0.0.0/0", ETHERNET, 25) };
    let server = Route { router, ..route("203.0.113.9/32", ETHERNET, 25) };
    let routes = [whole, server, route("0.0.0.0/1", VPN, 5), route("128.0.0.0/1", VPN, 5)];
    assert_eq!(on_their_own(&routes), ["203.0.113.9".parse::<IpAddr>().unwrap()]);
    assert!(!to_cover(&routes).contains(&server.prefix));
    assert!(on_their_own(&[whole, route("10.20.0.9/32", VPN, 5)]).is_empty());
    assert_eq!(on_their_own(&[Route { is_own_network: true, ..server }]), [] as [IpAddr; 0]);
}

/// They never leave the PC or its cable.
#[test]
fn some_routes_stay_as_they_are() {
    for text in [
        "127.0.0.0/8",
        "127.0.0.1/32",
        "224.0.0.0/4",
        "255.255.255.255/32",
        "169.254.0.0/16",
        "::1/128",
        "ff00::/8",
        "fe80::/64",
        "fe80::1/128",
    ] {
        assert!(to_cover(&[route(text, ETHERNET, 25)]).is_empty(), "{text}");
    }
}

/// Printers and other devices at home stay reachable as before.
#[test]
fn the_own_network_stays_as_it_is() {
    for text in ["192.168.1.0/24", "192.168.1.5/32", "192.168.1.255/32"] {
        let own_network = Route { is_own_network: true, ..route(text, ETHERNET, 281) };
        assert!(to_cover(&[own_network]).is_empty());
    }
    assert_eq!(to_cover(&[route("192.168.0.0/16", VPN, 5)]), prefixes(&["192.168.0.0/17", "192.168.128.0/17"]));
}

/// Two adapters can be in the same network. A route that is there already isn't added again.
#[test]
fn each_route_is_covered_once() {
    let routes = [route("0.0.0.0/0", ETHERNET, 25), route("0.0.0.0/0", WIFI, 50), route("0.0.0.0/1", VPN, 5)];
    assert_eq!(to_cover(&routes), prefixes(&["0.0.0.0/1", "128.0.0.0/1", "0.0.0.0/2", "64.0.0.0/2"]));
}

/// Printers and the router are there. On the way from home to work, this changes.
#[test]
fn the_own_networks_are_those_around_this_pc() {
    let around = |networks: &[&str]| {
        let own = networks.iter().map(|network| Route { is_own_network: true, ..route(network, WIFI, 300) });
        let routes: Vec<Route> = own.chain([route("0.0.0.0/0", WIFI, 50), route("10.20.0.0/16", VPN, 5)]).collect();
        own_networks(&routes)
    };
    let nowhere = around(&[]);
    assert!(
        prefixes(&["224.0.0.0/4", "255.255.255.255/32", "ff00::/8", "fe80::/10"]).iter().all(|it| nowhere.contains(it))
    );
    let at_home = around(&["127.0.0.0/8", "127.0.0.1/32", "192.168.1.0/24", "192.168.1.7/32", "192.168.1.255/32"]);
    assert_eq!(at_home, [nowhere.clone(), prefixes(&["192.168.1.0/24"])].concat());
    let with_ipv6 = around(&["::1/128", "fd01::/64", "fd01::7/128", "fe80::/64"]);
    assert_eq!(with_ipv6, [nowhere.clone(), prefixes(&["fd01::/64", "fe80::/64"])].concat());
    assert_eq!(around(&["10.7.0.0/16", "10.7.0.0/16", "224.0.0.0/4"]), [nowhere, prefixes(&["10.7.0.0/16"])].concat());
}

fn over(router: &str, route: Route) -> Route {
    Route { router: Some(router.parse().unwrap()), ..route }
}

fn own_network(prefix: &str, interface: u32) -> Route {
    Route { is_own_network: true, ..route(prefix, interface, 300) }
}

fn way_over(interface: u32, router: &str) -> Option<Way> {
    Some(Way { interface, router: router.parse().unwrap() })
}

/// A VPN's own packets can't go through Doorman, which would send them into the VPN again.
#[test]
fn the_way_to_the_server_of_a_vpn_leads_outside_the_vpn() {
    let cable = over("192.168.1.1", route("0.0.0.0/0", ETHERNET, 25));
    let wifi = over("192.168.2.1", route("0.0.0.0/0", WIFI, 50));
    let around = [own_network("192.168.1.0/24", ETHERNET), own_network("192.168.2.0/24", WIFI)];
    let vpn = [&around[..], &[route("0.0.0.0/1", VPN, 5), route("128.0.0.0/1", VPN, 5)]].concat();
    let server = "203.0.113.9".parse().unwrap();
    assert_eq!(way(&[&[cable, wifi], &vpn[..]].concat(), "203.0.113.9"), Some(VPN));
    assert_eq!(way_outside(&[&[cable, wifi], &vpn[..]].concat(), server), way_over(ETHERNET, "192.168.1.1"));
    assert_eq!(way_outside(&[&[wifi], &vpn[..]].concat(), server), way_over(WIFI, "192.168.2.1"));
    assert_eq!(way_outside(&vpn, server), None);
}

/// Some VPNs name a router for their tunnel. But it isn't a device around this PC.
#[test]
fn a_tunnel_with_a_router_is_no_way_outside() {
    let server = "203.0.113.9".parse().unwrap();
    let wifi = [own_network("192.168.2.0/24", WIFI), over("192.168.2.1", route("0.0.0.0/0", WIFI, 50))];
    let tunnel = [own_network("10.9.0.2/32", VPN), over("10.9.0.1", route("0.0.0.0/0", VPN, 1))];
    assert_eq!(way_outside(&[wifi, tunnel].concat(), server), way_over(WIFI, "192.168.2.1"));
    assert_eq!(way_outside(&tunnel, server), None);
}

#[test]
fn a_way_from_the_network_before_does_not_count() {
    let server = "203.0.113.9".parse().unwrap();
    let old = over("192.168.1.1", route("203.0.113.9/32", WIFI, 0));
    let now = [own_network("192.168.7.0/24", WIFI), over("192.168.7.1", route("0.0.0.0/0", WIFI, 50))];
    assert_eq!(way_only_to(&[&now[..], &[old]].concat(), server), way_over(WIFI, "192.168.1.1"));
    assert_eq!(way_only_to(&now, server), None);
    assert_eq!(way_outside(&[&now[..], &[old]].concat(), server), way_over(WIFI, "192.168.7.1"));
}

/// While its own VPN is on, Windows ignores the other ways to the internet. If the VPN has no IPv6, apps have to see that at
/// once. Only the VPN itself still needs one of the other ways.
#[test]
fn a_way_that_windows_ignores_is_only_for_the_vpn() {
    let ignored = |router, prefix| Route { is_ignored: true, ..over(router, route(prefix, WIFI, 50)) };
    let routes = [
        own_network("192.168.2.0/24", WIFI),
        ignored("192.168.2.1", "0.0.0.0/0"),
        ignored("fe80::1", "::/0"),
        route("0.0.0.0/0", VPN, 26),
    ];
    assert_eq!((way(&routes, "8.8.8.8"), way(&routes, "2001:db8::5")), (Some(VPN), None));
    assert_eq!(way(&routes[..3], "8.8.8.8"), None);
    assert_eq!(to_cover(&routes), prefixes(&["0.0.0.0/1", "128.0.0.0/1"]));
    assert_eq!(way_outside(&routes, "203.0.113.11".parse().unwrap()), way_over(WIFI, "192.168.2.1"));
}

/// Without Doorman, what it covers would leave over these adapters. The filters of others are about them.
#[test]
fn some_adapters_lead_out() {
    let cable = over("192.168.1.1", route("0.0.0.0/0", ETHERNET, 25));
    let around = [own_network("192.168.1.0/24", ETHERNET), over("192.168.2.1", route("0.0.0.0/0", WIFI, 50)), cable];
    let exits = |routes: &[Route]| exits(routes, &to_cover(routes));
    assert_eq!(exits(&around), [vec![ETHERNET], vec![]], "Windows doesn't use the other one");
    let company = [&around[..], &[route("10.20.0.0/16", VPN, 5), route("fd20::/64", VPN, 5)]].concat();
    assert_eq!(exits(&company), [vec![ETHERNET, VPN], vec![VPN]]);
    let server = over("192.168.1.1", route("203.0.113.9/32", ETHERNET, 25));
    let whole = [&around[..], &[server, route("0.0.0.0/1", VPN, 5), route("128.0.0.0/1", VPN, 5)]].concat();
    assert_eq!(exits(&whole), [vec![VPN], vec![]], "only the VPN itself uses the cable");
}

/// Such as while the PC shares its connection with a phone.
#[test]
fn doorman_comes_back_to_itself_over_an_adapter_that_forwards() {
    let forwarding = |route: Route| Route { forwards: true, ..route };
    let leads_back = |routes: &[Route]| lead_back(routes, &to_cover(routes));
    let (ethernet, wifi) = (route("0.0.0.0/0", ETHERNET, 25), route("0.0.0.0/0", WIFI, 50));
    assert!(!leads_back(&[ethernet, wifi]));
    assert!(leads_back(&[forwarding(ethernet), wifi]));
    assert!(!leads_back(&[ethernet, forwarding(wifi)]), "nothing leaves there now");
    assert!(!leads_back(&[ethernet, forwarding(own_network("192.168.137.0/24", WIFI))]), "the phone is there");
    let vpn = [route("0.0.0.0/1", VPN, 5), route("128.0.0.0/1", VPN, 5)];
    assert!(!leads_back(&[&[forwarding(ethernet)][..], &vpn].concat()), "everything leaves through the VPN");
}

/// The connections that are open when somebody switches Doorman off still go through its adapter, because they have its
/// address. New ones take any other way, and this one only if there is no other.
#[test]
fn a_last_resort_leaves_every_other_way_first() {
    let doorman = |stay| {
        last_resort(stay).into_iter().map(|prefix| Route { interface: DOORMAN, ..route(&prefix.to_string(), 0, 9_999) })
    };
    assert_eq!(last_resort([true, false]), prefixes(&["0.0.0.0/0"]));
    assert_eq!(last_resort([true, true]), prefixes(&["0.0.0.0/0", "::/0"]));
    assert_eq!(last_resort([false, false]), []);
    let routes: Vec<Route> = [route("0.0.0.0/0", WIFI, 50)].into_iter().chain(doorman([true, true])).collect();
    assert_eq!((way(&routes, "8.8.8.8"), way(&routes, "2001:db8::1")), (Some(WIFI), Some(DOORMAN)));
    assert!(
        to_cover(&routes[..1]).iter().all(|prefix| !last_resort([true, true]).contains(prefix)),
        "both can be there"
    );
}

#[test]
fn two_prefixes_have_the_narrower_one_in_common() {
    let and = |one: &str, other: &str| {
        let [one, other]: [Prefix; 2] = [one, other].map(|text| text.parse().unwrap());
        assert_eq!(one.and(other), other.and(one));
        one.and(other).map(|both| both.to_string())
    };
    assert_eq!(and("192.168.0.0/16", "192.168.1.0/24").as_deref(), Some("192.168.1.0/24"));
    assert_eq!(and("192.168.1.0/24", "192.168.1.20/32").as_deref(), Some("192.168.1.20/32"));
    assert_eq!(and("fe80::/10", "fe80::/10").as_deref(), Some("fe80::/10"));
    assert_eq!(and("0.0.0.0/0", "10.0.0.0/8").as_deref(), Some("10.0.0.0/8"));
    for (one, other) in [("192.168.1.0/24", "192.168.2.0/24"), ("0.0.0.0/0", "::/0"), ("10.0.0.1/32", "10.0.0.2/32")] {
        assert_eq!(and(one, other), None, "{one} and {other}");
    }
}

#[test]
fn some_networks_are_for_all_devices_at_once() {
    let is_for_all = |text: &str| text.parse::<Prefix>().unwrap().is_for_all();
    assert!(["224.0.0.0/4", "255.255.255.255/32", "ff00::/8"].into_iter().all(is_for_all));
    assert!(!["192.168.1.0/24", "169.254.0.0/16", "fe80::/10"].into_iter().any(is_for_all));
}

/// This is how Doorman recognizes a network.
#[test]
fn the_router_in_use_comes_first() {
    let over = |router: &str, route: Route| Route { router: Some(router.parse().unwrap()), ..route };
    let routes = [
        over("192.168.1.1", route("0.0.0.0/0", WIFI, 50)),
        over("10.0.0.1", route("0.0.0.0/0", ETHERNET, 25)),
        over("fe80::1", route("::/0", ETHERNET, 25)),
        over("10.0.0.2", route("10.20.0.0/16", ETHERNET, 25)),
        route("0.0.0.0/0", VPN, 5),
    ];
    let routers: Vec<String> = ways_out(&routes).iter().map(|way| way.router.to_string()).collect();
    assert_eq!(routers, ["10.0.0.1", "192.168.1.1"]);
    assert_eq!(ways_out(&routes[2..]), []);
}

#[test]
fn every_device_is_in_one_of_these_and_no_group() {
    let count = |address: &str| {
        let address = address.parse().unwrap();
        single_devices().iter().filter(|prefix| prefix.contains(address)).count()
    };
    for device in ["1.1.1.1", "192.168.1.1", "223.255.255.254", "2001:db8::1", "fd00::1", "fe80::1"] {
        assert_eq!(count(device), 1, "{device}");
    }
    for group in ["224.0.0.251", "255.255.255.255", "ff02::fb"] {
        assert_eq!(count(group), 0, "{group}");
    }
}
