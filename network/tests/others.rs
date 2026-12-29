//! Which filters of others count for connections through Doorman.

use doorman_network::others::{Combined, Condition, Exit, Property, Question, Rule, Values, combine, counts};

const WIFI: Exit = Exit { luid: 71, index: 5, kind: 71, tunnel: 0, profile: 2 };
const VPN: Exit = Exit { luid: 53, index: 9, kind: 53, tunnel: 0, profile: 1 };

fn is(property: Property, expected: u64) -> Option<Question> {
    Some(Question { field: property as u128, property, expected, is_negated: false })
}

fn is_not(property: Property, expected: u64) -> Option<Question> {
    Some(Question { field: property as u128, property, expected, is_negated: true })
}

fn blocks(questions: &[Option<Question>], exits: &[Exit]) -> bool {
    counts(true, questions, exits)
}

fn permits(questions: &[Option<Question>], exits: &[Exit]) -> bool {
    counts(false, questions, exits)
}

/// Such as a rule of Windows' firewall that blocks an app everywhere. Apps and addresses are the same through Doorman.
#[test]
fn a_filter_that_does_not_ask_about_the_adapter_counts() {
    assert!(blocks(&[], &[WIFI]) && permits(&[], &[WIFI]));
}

/// Doorman's own adapter is a public network for Windows, but the one behind it can be private.
#[test]
fn a_rule_for_private_networks_counts_at_home() {
    let (private, public) = ([is(Property::Profile, 2)], [is(Property::Profile, 1)]);
    assert!(blocks(&private, &[WIFI]) && !blocks(&public, &[WIFI]));
    assert!(!blocks(&private, &[VPN]) && blocks(&public, &[VPN]));
}

/// It lets everything through the VPN, and blocks the rest.
#[test]
fn a_kill_switch_sees_whether_the_vpn_is_on() {
    let through_vpn = [is(Property::Luid, 53)];
    assert!(permits(&through_vpn, &[VPN]) && !permits(&through_vpn, &[WIFI]));
    let not_through_vpn = [is_not(Property::Luid, 53)];
    assert!(!blocks(&not_through_vpn, &[VPN]) && blocks(&not_through_vpn, &[WIFI]));
}

/// As in Windows itself: one answer is enough for the same question, and different questions all need one.
#[test]
fn a_filter_can_ask_several_questions() {
    let on_wifi_or_cable = [is(Property::Kind, 6), is(Property::Kind, 71)];
    assert!(blocks(&on_wifi_or_cable, &[WIFI]) && !blocks(&on_wifi_or_cable, &[VPN]));
    let on_private_wifi = [is(Property::Kind, 71), is(Property::Profile, 2)];
    assert!(blocks(&on_private_wifi, &[WIFI]));
    assert!(!blocks(&on_private_wifi, &[Exit { profile: 1, ..WIFI }]));
    assert!(!blocks(&[is(Property::Index, 5), is(Property::Tunnel, 11)], &[WIFI]));
}

/// With a VPN only for a company, some connections leave through it, and others don't. Nobody's protection may get weaker.
#[test]
fn with_two_ways_out_the_strict_answer_counts() {
    let private = [is(Property::Profile, 2)];
    assert!(blocks(&private, &[VPN, WIFI]) && !permits(&private, &[VPN, WIFI]));
    assert!(permits(&[is(Property::Tunnel, 0)], &[VPN, WIFI]));
}

#[test]
fn a_question_that_doorman_does_not_know_gets_the_strict_answer() {
    assert!(blocks(&[None], &[WIFI]) && !permits(&[None], &[WIFI]));
    assert!(!blocks(&[None, is(Property::Profile, 1)], &[WIFI]), "the other one is clear");
}

#[test]
fn without_a_way_out_nothing_is_permitted() {
    assert!(blocks(&[], &[]) && !permits(&[], &[]));
}

const APP: u128 = 1;
const PORT: u128 = 2;
const USERS: u128 = 3;
const PACKAGE: u128 = 4;
const ADDRESS: u128 = 5;

/// Its users are the numbers of all lists that name them.
#[derive(Clone, Debug)]
struct Connection {
    app: u8,
    port: u128,
    users: Vec<u8>,
}

fn condition(field: u128, values: Values) -> Condition<()> {
    Condition { field, values, original: () }
}

fn app(app: u8) -> Condition<()> {
    condition(APP, Values::One(vec![app]))
}

fn ports(from: u128, to: u128) -> Condition<()> {
    condition(PORT, Values::Range(from, to))
}

fn users(list: u8) -> Condition<()> {
    condition(USERS, Values::Unclear(vec![list]))
}

fn permit(conditions: &[Condition<()>]) -> Rule<()> {
    Rule { name: String::new(), blocks: false, conditions: conditions.to_vec() }
}

fn block(conditions: &[Condition<()>]) -> Rule<()> {
    Rule { blocks: true, ..permit(conditions) }
}

impl Connection {
    /// As Windows does it: the first rule that holds decides.
    fn is_blocked_by(&self, rules: &[Rule<()>]) -> bool {
        let holds = |condition: &Condition<()>| match &condition.values {
            Values::One(app) => app[0] == self.app,
            Values::Range(from, to) => (*from..=*to).contains(&self.port),
            Values::Unclear(list) => self.users.contains(&list[0]),
        };
        let rule = rules.iter().find(|rule| {
            [APP, PORT, USERS, PACKAGE].into_iter().all(|field| {
                let mut same = rule.conditions.iter().filter(|condition| condition.field == field).peekable();
                same.peek().is_none() || same.any(holds)
            })
        });
        rule.is_some_and(|rule| rule.blocks)
    }
}

impl Connection {
    fn is_blocked_with(&self, all: &Combined<()>) -> bool {
        let is_always_blocked = all.always_blocked.iter().any(|rule| self.is_blocked_by(std::slice::from_ref(rule)));
        is_always_blocked || self.is_blocked_by(&all.rules)
    }
}

fn to(app: u8, port: u128) -> Connection {
    Connection { app, port, users: Vec::new() }
}

#[test]
fn what_one_group_blocks_is_blocked() {
    let all = combine(vec![vec![block(&[app(1)])], vec![block(&[ports(80, 80)])]]);
    assert!(to(1, 443).is_blocked_with(&all) && to(2, 80).is_blocked_with(&all));
    assert!(!to(2, 443).is_blocked_with(&all) && all.is_exact);
}

/// Windows takes no notice of a permit for good after any other permit. So there may only be one kind.
#[test]
fn the_list_ends_with_the_permit_for_all_that_nobody_blocks() {
    assert_eq!(combine::<()>(vec![]).rules, [permit(&[])]);
    let all = combine(vec![vec![block(&[app(1)]), permit(&[app(2)]), permit(&[])]]);
    assert_eq!(
        (all.always_blocked, all.rules),
        (vec![block(&[app(1)])], vec![permit(&[])]),
        "nobody would block app 2"
    );
}

#[test]
fn an_exception_only_counts_in_its_own_group() {
    let only_app_1 = vec![permit(&[app(1)]), block(&[])];
    let all = combine(vec![only_app_1, vec![permit(&[app(2)]), block(&[ports(80, 80)])]]);
    assert!(!to(1, 443).is_blocked_with(&all) && to(1, 80).is_blocked_with(&all));
    assert!(to(2, 443).is_blocked_with(&all) && to(2, 80).is_blocked_with(&all));
}

/// While the VPN is on, its kill switch lets everything through it.
#[test]
fn after_a_rule_for_everything_no_other_counts() {
    let all = combine(vec![vec![permit(&[]), block(&[])], vec![block(&[app(1)])]]);
    assert!(to(1, 80).is_blocked_with(&all) && !to(2, 80).is_blocked_with(&all));
}

/// As on each PC: Windows lets some services only use some ports, and lets apps from its store only do what they may.
#[test]
fn rules_for_users_of_several_groups_go_together() {
    const SERVICE: u8 = 1;
    const SERVICES: u8 = 2;
    const MAY_USE_THE_INTERNET: u8 = 3;
    const STORE_APP: u8 = 4;
    let store_app = condition(PACKAGE, Values::Unclear(vec![STORE_APP]));
    let services = vec![permit(&[users(SERVICE), ports(80, 80)]), block(&[users(SERVICES)])];
    let store_apps = vec![permit(&[store_app.clone(), users(MAY_USE_THE_INTERNET)]), block(&[store_app])];
    let all = combine(vec![store_apps, services, vec![block(&[app(7)])]]);
    let by = |users: &[u8], port| Connection { app: 1, port, users: users.to_vec() };
    assert!(!by(&[SERVICE, SERVICES], 80).is_blocked_with(&all));
    assert!(by(&[SERVICE, SERVICES], 81).is_blocked_with(&all));
    assert!(!by(&[STORE_APP, MAY_USE_THE_INTERNET], 80).is_blocked_with(&all));
    assert!(by(&[STORE_APP], 80).is_blocked_with(&all) && !by(&[], 80).is_blocked_with(&all));
    assert!(all.is_exact);
}

/// Then the others have to keep the last word themselves.
#[test]
fn doorman_says_if_it_cannot_combine_them() {
    let group = |list| vec![permit(&[users(list), ports(80, 80)]), block(&[users(list + 1)])];
    assert!(combine(vec![group(1)]).is_exact);
    assert!(!combine(vec![group(1), group(3)]).is_exact);
}

/// Windows needs seconds to change thousands of rules.
#[test]
fn rules_that_only_differ_in_the_app_become_one() {
    let firewall = vec![block(&[app(1)]), block(&[app(2)]), permit(&[app(3)]), permit(&[app(4)]), block(&[])];
    let all = combine(vec![firewall]);
    assert_eq!(all.always_blocked, [block(&[app(1), app(2)])]);
    assert_eq!(all.rules, [permit(&[app(3), app(4)]), block(&[]), permit(&[])]);
    // Windows needs all conditions about the same field next to each other.
    let at_port_80 = |number| block(&[app(number), ports(80, 80)]);
    let all = combine(vec![vec![at_port_80(1), at_port_80(2)]]);
    assert_eq!(all.always_blocked, [block(&[app(1), app(2), ports(80, 80)])]);
    let named = |name: &str, number| Rule { name: name.into(), ..block(&[app(number)]) };
    let all = combine(vec![vec![named("a", 1), named("b", 2), named("c", 3)]]);
    assert_eq!(all.always_blocked[0].name, "a and others");
}

/// Such as lists of blocked addresses. Nobody knows how many Windows takes in one rule.
#[test]
fn a_rule_does_not_get_longer_than_a_thousand_conditions() {
    let list = |list: u128| {
        let addresses =
            (0..1000).map(|number| condition(ADDRESS, Values::Range(list << 16 | number, list << 16 | number)));
        block(&addresses.collect::<Vec<_>>())
    };
    let all = combine(vec![(0..50).map(list).collect()]);
    assert_eq!(all.always_blocked, (0..50).map(list).collect::<Vec<_>>());

    let app = |number: u16| block(&[condition(APP, Values::One(number.to_be_bytes().to_vec()))]);
    let all = combine(vec![(0..2500).map(app).collect()]);
    let lengths: Vec<usize> = all.always_blocked.iter().map(|rule| rule.conditions.len()).collect();
    assert_eq!(lengths, [1000, 1000, 500]);
}

#[test]
fn other_rules_stay_as_they_are() {
    let for_all = permit(&[ports(80, 80)]);
    let group = vec![
        permit(&[app(1), ports(53, 53)]),
        permit(&[app(2), ports(80, 80)]),
        for_all.clone(),
        block(&[app(3)]),
        permit(&[app(4), ports(53, 53)]),
        block(&[]),
    ];
    let with_last = group.iter().cloned().chain([permit(&[])]);
    assert_eq!(combine(vec![group.clone()]).rules, with_last.collect::<Vec<_>>());
}

/// The groups that Windows 11 has, with a firewall that only lets 200 apps out, and the kill switch of a VPN that is on.
#[test]
fn the_list_stays_short_on_a_real_pc() {
    const SVCHOST: u8 = 0;
    const ALL_SERVICES: u8 = 100;
    const MAY_USE_THE_INTERNET: u8 = 101;
    let store_app = condition(PACKAGE, Values::Unclear(vec![102]));
    let service = |number: u8| permit(&[app(SVCHOST), users(number), ports(number.into(), number.into())]);
    let mut services: Vec<_> = (1..45).map(service).collect();
    services.push(block(&[users(ALL_SERVICES)]));
    let store_apps = vec![permit(&[store_app.clone(), users(MAY_USE_THE_INTERNET)]), block(&[store_app])];
    let mut firewall = vec![block(&[app(201)]), block(&[app(202), ports(80, 80)])];
    firewall.extend((SVCHOST..200).map(|number| permit(&[app(number)])));
    firewall.push(block(&[]));
    let kill_switch = vec![block(&[ports(53, 53)]), permit(&[]), block(&[])];
    let all = combine(vec![kill_switch, store_apps, services, firewall]);
    assert!(all.is_exact && all.rules.len() < 150, "{} rules", all.rules.len());

    let by = |app, users: &[u8], port| Connection { app, port, users: users.to_vec() }.is_blocked_with(&all);
    assert!(!by(SVCHOST, &[7, ALL_SERVICES], 7) && by(SVCHOST, &[7, ALL_SERVICES], 8));
    assert!(!by(1, &[], 443) && by(1, &[], 53) && by(201, &[], 443) && by(203, &[], 443));
    assert!(
        !by(1, &[102, MAY_USE_THE_INTERNET], 443) && by(1, &[102], 443) && by(203, &[102, MAY_USE_THE_INTERNET], 443)
    );
}

/// Thousands of groups that nobody would think of.
#[test]
fn the_list_blocks_exactly_what_one_of_the_groups_blocks() {
    let mut seed = 1_u64;
    let mut below = |limit: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % limit
    };
    let (mut blocked, mut unclear) = (0, 0);
    for round in 0..4000 {
        let has_users = round % 2 == 1;
        let groups: Vec<Vec<Rule<()>>> = (0..=below(3))
            .map(|_| {
                let rules = (0..=below(5)).map(|_| {
                    let mut conditions = Vec::new();
                    for _ in 0..below(3) {
                        conditions.push(app(below(3) as u8));
                    }
                    for _ in 0..below(3) {
                        let from = below(5);
                        conditions.push(ports(from.into(), (from + below(3)).into()));
                    }
                    if has_users && below(2) == 0 {
                        conditions.push(users(below(3) as u8));
                    }
                    if below(2) == 0 { block(&conditions) } else { permit(&conditions) }
                });
                rules.collect()
            })
            .collect();
        let all = combine(groups.clone());
        unclear += u32::from(!all.is_exact);
        for number in 0..4 * 8 * 8 {
            let users = (0..3).filter(|list| number >> list & 1 == 1).collect();
            let connection = Connection { app: (number >> 6) as u8, port: number >> 3 & 7, users };
            let expected = groups.iter().any(|group| connection.is_blocked_by(group));
            let is_blocked = connection.is_blocked_with(&all);
            blocked += u32::from(expected);
            // Doorman may be stricter where it can't tell which users two lists have in common.
            let is_right = if has_users { is_blocked || !expected } else { is_blocked == expected };
            assert!(is_right || !all.is_exact, "{connection:?} {expected}\n{groups:#?}\n{:#?}", all.rules);
        }
    }
    assert!(blocked > 100_000 && (1..200).contains(&unclear), "{blocked} blocked, {unclear} unclear");
}
