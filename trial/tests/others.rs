//! Which filters of others count for connections through Doorman.

use doorman_trial::others::{Exit, Property, Question, counts};

const WIFI: Exit = Exit { luid: 71, index: 5, kind: 71, tunnel: 0, profile: 2 };
const VPN: Exit = Exit { luid: 53, index: 9, kind: 53, tunnel: 0, profile: 1 };

fn is(property: Property, expected: u64) -> Option<Question> {
    Some(Question { property, expected, is_negated: false })
}

fn is_not(property: Property, expected: u64) -> Option<Question> {
    Some(Question { property, expected, is_negated: true })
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
