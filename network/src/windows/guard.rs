//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::collections::{BTreeSet, HashSet};
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use std::{env, io, mem};

use super::copies::{Copies, Others};
use super::filter::{Condition, Direction, Filters, RULES, Verdict};
use super::interfaces;
use super::network::{Settings, nobody};
use super::state::Access;
use super::token::Token;
use crate::log;
use crate::name_servers::QUESTIONS;
use crate::others::Exit;
use crate::packet::Ends;
use crate::routes::{Prefix, Route, on_their_own, own_networks, single_devices};

/// The number of this protocol.
pub const UDP: u8 = 17;

/// What has to happen to something that goes directly, because it doesn't pass Doorman.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direct {
    pub blocks: bool,
    /// The paths of the programs. None for all of them.
    pub programs: Option<Vec<String>>,
    /// The ports on this PC that it is about. Empty for all of them.
    pub from_ports: Vec<u16>,
    /// None for all devices.
    pub to: Option<Prefix>,
    pub port: Option<u16>,
    /// Whether it is only for calls and the like.
    pub is_only_udp: bool,
    /// Whether it is only for devices nearby, also while everything goes directly.
    pub is_only_nearby: bool,
}

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    address: IpAddr,
    /// What others say about connections through Doorman.
    copies: Option<Copies>,
    /// The filters that let Doorman ask whether somebody shuts it out, and what they were made from.
    question: Option<(Place, Filters)>,
    /// All other filters, those with Doorman's rules at the end, and what they were made from.
    own: Option<(Situation, [Filters; 2])>,
    /// Whether nothing restricts apps for sure. After a crash in strict mode, there can be filters from before.
    is_open: bool,
    blocking: Arc<Blocking>,
}

/// The numbers of the filters that block something that goes directly: those of now, and the ones before, which can still have
/// blocked something.
#[derive(Default)]
pub struct Blocking(Mutex<[HashSet<u64>; 2]>);

impl Blocking {
    /// While Doorman changes its filters, this waits until it has all numbers.
    pub fn has(&self, filter: u64) -> bool {
        self.0.lock().unwrap().iter().any(|filters| filters.contains(&filter))
    }
}

/// What Doorman wants to restrict right now.
#[derive(Clone, Default, PartialEq)]
pub struct Restrictions {
    /// The paths of the programs that may not use the network at all.
    pub blocked_apps: BTreeSet<String>,
    /// The first one that fits decides.
    pub direct: Vec<Direct>,
    /// Apps can send and get nothing more through Doorman at these ports of UDP, such as in a call that has to stop.
    pub stopped_ports: BTreeSet<u16>,
    /// These connections were open before Doorman's restrictions. They may go on.
    pub older: BTreeSet<Ends>,
    /// Nothing may go around Doorman, also not while somebody shuts it out. The restrictions stay when it crashes.
    pub is_strict: bool,
}

/// Where Doorman's filters are.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    /// Doorman's own one.
    group: u128,
    comes_first: bool,
    /// Whether Doorman knows all that others block. Else they have to keep the last word themselves.
    are_rules_complete: bool,
}

/// What the other filters depend on.
#[derive(Clone, PartialEq)]
struct Situation {
    group: u128,
    /// How apps get to Doorman.
    access: Access,
    /// Apps may go to all of these without Doorman.
    own_networks: Vec<Prefix>,
    vpn_servers: Vec<IpAddr>,
    /// Windows asks each of them through the adapter that it belongs to, such as one of a company's VPN.
    name_servers: Vec<IpAddr>,
    restrictions: Restrictions,
}

/// The highest level decides.
mod level {
    /// How Doorman finds out whether somebody else blocks the way.
    pub const QUESTION: u8 = 15;
    pub const WITHIN_THIS_PC: u8 = 14;
    pub const STOPPED: u8 = 13;
    /// And the one above it.
    pub const RULES_OF_OTHERS: u8 = 11;
    pub const EXCEPTIONS: u8 = 9;
    pub const ALL_THE_REST: u8 = 1;
    /// These two are in the group with Doorman's rules.
    pub const FREE: u8 = 15;
    pub const RULES: u8 = 1;
}

impl<'a> Guard<'a> {
    /// The adapter has this address. The last one gets the numbers of the filters that block something that goes directly.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr, blocking: Arc<Blocking>) -> Self {
        Self { settings, adapter, address, copies: None, question: None, own: None, is_open: false, blocking }
    }

    /// Finds out how apps get to Doorman. Without it, connections would leave over these exits. It can't take any if its own
    /// ones come back to it.
    pub fn ask(&mut self, exits: [Vec<Exit>; 2], come_back: bool, is_strict: bool) -> io::Result<Access> {
        let (group, comes_first) = Filters::take_place()?;
        let are_rules_complete = self.update_copies(group, exits)?;
        let place = Place { group, comes_first, are_rules_complete };
        if self.question.as_ref().is_none_or(|(before, _)| *before != place) {
            let filters = Filters::of_doorman(group, self.question.as_ref().map(|(_, filters)| filters))?;
            let [program, user] = own_service()?;
            let question = [Condition::Through(self.adapter), program, user];
            let permit = if are_rules_complete { Verdict::PermitForGood } else { Verdict::Permit };
            filters.add(permit, level::QUESTION, Direction::Out, &question)?;
            filters.add(Verdict::PermitForGood, level::QUESTION, Direction::In, &question)?;
            self.question = Some((place, filters));
        }
        Ok(match (come_back || interfaces::is_refused(nobody(self.address)), is_strict) {
            (false, _) => Access::Open,
            (true, false) => Access::Aside,
            (true, true) => Access::Closed,
        })
    }

    /// From now on, everything has to go through Doorman, except for what doesn't need it.
    pub fn restrict(
        &mut self,
        access: Access,
        restrictions: Restrictions,
        routes: &[Route],
        mut name_servers: Vec<IpAddr>,
    ) -> io::Result<()> {
        name_servers.sort();
        let (own_networks, vpn_servers) = (own_networks(routes), on_their_own(routes));
        let group = Filters::take_place()?.0;
        self.adapt_to(Situation { group, access, own_networks, vpn_servers, name_servers, restrictions })
    }

    /// Whether new connections go around Doorman right now, as far as it knows.
    pub fn is_aside(&self) -> bool {
        self.own.as_ref().is_none_or(|(situation, _)| situation.access == Access::Aside)
    }

    /// Without restrictions, while nobody needs Doorman. What others say still counts for the connections that stay.
    pub fn rest(&mut self, exits: [Vec<Exit>; 2]) -> io::Result<()> {
        let (group, _) = Filters::take_place()?;
        self.update_copies(group, exits)?;
        if self.is_open { Ok(()) } else { self.open() }
    }

    /// Returns whether Doorman knows all that others block.
    fn update_copies(&mut self, group: u128, exits: [Vec<Exit>; 2]) -> io::Result<bool> {
        let others = Others::read()?;
        let rules = others.rules(&exits);
        let copies = match &mut self.copies {
            Some(copies) if copies.group == group => copies,
            _ => self.copies.insert(Copies::new(group, level::RULES_OF_OTHERS, self.adapter)?),
        };
        let start = Instant::now();
        if copies.update(&rules)? {
            log!("rules of others\t{rules}\tafter {} ms", start.elapsed().as_millis());
        }
        Ok(rules.are_complete())
    }

    /// Someone stops Doorman, so its restrictions end. The copies stay until this is dropped, because Windows can need seconds
    /// to remove them. They are only for connections through Doorman.
    pub fn open(&mut self) -> io::Result<()> {
        self.own = None;
        Filters::remove_lasting()?;
        self.is_open = true;
        Ok(())
    }

    fn adapt_to(&mut self, situation: Situation) -> io::Result<()> {
        if self.own.as_ref().is_some_and(|(before, _)| *before == situation) {
            return Ok(());
        }
        self.is_open = false;
        let mut blocking = self.blocking.0.lock().unwrap();
        let before = |at: usize| self.own.as_ref().map(|(_, filters)| &filters[at]);
        let filters = [Filters::of_doorman(situation.group, before(0))?, Filters::of_doorman(RULES, before(1))?];
        let new = self.fill_rules(&filters[1], &situation)?;
        self.fill(&filters[0], &situation)?;
        blocking[1] = mem::replace(&mut blocking[0], new);
        let was_strict = self.own.as_ref().map(|(before, _)| before.restrictions.is_strict);
        let is_strict = situation.restrictions.is_strict;
        if is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let (older, stopped_ports) = Default::default();
            let restrictions = Restrictions { older, stopped_ports, ..situation.restrictions.clone() };
            let lasting = Situation { name_servers: Vec::new(), restrictions, ..situation.clone() };
            Filters::replace_lasting(situation.group, |[filters, rules]| {
                self.fill_rules(rules, &lasting)?;
                self.fill(filters, &lasting)
            })?;
        } else if was_strict != Some(false) {
            Filters::remove_lasting()?; // there can also be some from before a crash
        }
        if was_strict.is_some_and(|before| before != is_strict) {
            log!("network\tstrict mode: {is_strict}");
        }
        self.own = Some((situation, filters)); // the ones before go now, all at once
        Ok(())
    }

    /// Everything has to go through Doorman, except for this.
    fn fill(&self, filters: &Filters, situation: &Situation) -> io::Result<()> {
        let add = |verdict, level, conditions: &[Condition]| filters.add(verdict, level, Direction::Out, conditions);
        let except = |conditions: &[Condition]| add(Verdict::Permit, level::EXCEPTIONS, conditions);
        add(Verdict::Permit, level::WITHIN_THIS_PC, &[Condition::WithinThisPc])?;
        for app in situation.restrictions.blocked_apps.iter().filter(|app| Path::new(app).exists()) {
            add(Verdict::Block, level::STOPPED, &[Condition::App(app.clone())])?;
        }
        for port in &situation.restrictions.stopped_ports {
            let port = [Condition::Protocol(UDP), Condition::Through(self.adapter), Condition::FromPort(*port)];
            for direction in [Direction::Out, Direction::In] {
                filters.add(Verdict::Block, level::STOPPED, direction, &port)?;
            }
        }
        except(&own_service()?)?;
        for prefix in &self.settings.only {
            add(Verdict::Block, level::ALL_THE_REST, &[Condition::To(*prefix)])?;
        }
        if self.settings.only.is_empty() {
            const TCP: u8 = 6;
            for icmp in [1, 58] {
                except(&[Condition::Protocol(icmp)])?; // pings, which Windows sends for Doorman
            }
            for port in [67, 547] {
                except(&[Condition::Protocol(UDP), Condition::ToPort(port)])?; // the own address (DHCP)
            }
            for network in &situation.own_networks {
                except(&[Condition::To(*network)])?;
            }
            // From the start, because Windows doesn't tell a program when its packet gets blocked. A VPN then waits for
            // seconds until it sends the next one.
            for vpn in self.settings.vpns.iter().filter(|vpn| Path::new(vpn).exists()) {
                except(&[Condition::App(vpn.clone())])?;
            }
            for server in &situation.vpn_servers {
                except(&[Condition::To(Prefix::only(*server))])?;
            }
            for server in &situation.name_servers {
                except(&[Condition::To(Prefix::only(*server)), Condition::ToPort(QUESTIONS)])?;
            }
            for Ends { source, destination } in &situation.restrictions.older {
                let to = Condition::To(Prefix::only(destination.ip()));
                let ports = [Condition::FromPort(source.port()), Condition::ToPort(destination.port())];
                except(&[&[Condition::Protocol(TCP), to][..], &ports].concat())?;
            }
            if !filters.are_lasting() {
                // While Doorman runs, what leaves a container comes to it a step later, as from a virtual machine.
                except(&[Condition::InContainer])?;
            }
            if situation.access != Access::Aside {
                add(Verdict::Block, level::ALL_THE_REST, &[])?;
            }
            if situation.restrictions.is_strict {
                self.fill_forwarded(filters, &situation.own_networks)?;
            }
        }
        Ok(())
    }

    /// No program of this PC sends these packets. While Doorman runs, they come to it like all others. Without it, they would
    /// leave directly.
    fn fill_forwarded(&self, filters: &Filters, own_networks: &[Prefix]) -> io::Result<()> {
        let add =
            |verdict, level, conditions: &[Condition]| filters.add(verdict, level, Direction::Forwarded, conditions);
        add(Verdict::Permit, level::EXCEPTIONS, &[Condition::Through(self.adapter)])?;
        for network in own_networks {
            add(Verdict::Permit, level::EXCEPTIONS, &[Condition::To(*network)])?;
        }
        add(Verdict::Block, level::ALL_THE_REST, &[])
    }
}

impl Guard<'_> {
    /// What Doorman's rules say about programs, addresses and ports, as far as it isn't Doorman itself that decides. Returns the
    /// numbers of the filters that block something.
    ///
    /// Over UDP, they are also for what comes to Doorman: Windows knows the program of each packet, and Doorman would be too late
    /// for one that quits at once. What goes to many devices together stays out of it. Apps look for others there, and every app
    /// needs that. So it is with the questions for the addresses of sites, and with the own address (DHCP).
    fn fill_rules(&self, filters: &Filters, situation: &Situation) -> io::Result<HashSet<u64>> {
        const SEARCH: u16 = 5353; // for the names of devices nearby
        let (rules, mut blocking) = (&situation.restrictions.direct, HashSet::new());
        if rules.is_empty() || !self.settings.only.is_empty() {
            return Ok(blocking);
        }
        let udp = |port| vec![Condition::Protocol(UDP), port];
        let ports = [QUESTIONS, 67, 547].map(|port| udp(Condition::ToPort(port)));
        let free = [vec![Condition::WithinThisPc], own_service()?.to_vec(), udp(Condition::FromPort(SEARCH))];
        for conditions in free.iter().chain(&ports) {
            for direction in [Direction::Out, Direction::In] {
                filters.add(Verdict::Permit, level::FREE, direction, conditions)?;
            }
        }
        let nearby: Vec<Prefix> = situation.own_networks.iter().filter(|it| !it.is_for_all()).copied().collect();
        let everywhere = single_devices();
        for (rule, position) in rules.iter().rev().zip(0..) {
            let programs = rule.programs.iter().flatten().filter(|path| Path::new(path).exists());
            let programs: Vec<Condition> = programs.cloned().map(Condition::App).collect();
            if rule.programs.is_some() && programs.is_empty() {
                continue;
            }
            let farthest = if rule.is_only_nearby { &nearby } else { &everywhere };
            let goes_all = situation.access == Access::Aside;
            let places = [(farthest, true), (if goes_all { farthest } else { &nearby }, false)];
            for (networks, is_udp) in places.into_iter().filter(|(_, is_udp)| *is_udp || !rule.is_only_udp) {
                for is_ipv4 in [true, false] {
                    let networks = networks.iter().filter(|network| network.address().is_ipv4() == is_ipv4);
                    let to = networks.filter_map(|network| rule.to.map_or(Some(*network), |to| to.and(*network)));
                    let to: Vec<Condition> = to.map(Condition::To).collect();
                    if to.is_empty() {
                        continue;
                    }
                    let from_ports: Vec<Condition> = rule.from_ports.iter().copied().map(Condition::FromPort).collect();
                    let port = rule.port.map(Condition::ToPort);
                    let protocol = is_udp.then_some(Condition::Protocol(UDP));
                    let conditions = [&programs[..], &from_ports, &to, port.as_slice(), protocol.as_slice()].concat();
                    let verdict = if rule.blocks { Verdict::Block } else { Verdict::Permit };
                    // Over UDP, others can also begin, such as the other phone in a call.
                    let directions = if is_udp { &[Direction::Out, Direction::In][..] } else { &[Direction::Out] };
                    for direction in directions {
                        let numbers = filters.add_at(verdict, (level::RULES, position), *direction, &conditions)?;
                        blocking.extend(numbers.into_iter().filter(|_| rule.blocks));
                    }
                }
            }
        }
        Ok(blocking)
    }
}

/// Another user could run Doorman's program too, and have it do something else.
fn own_service() -> io::Result<[Condition; 2]> {
    Ok([Condition::App(env::current_exe()?.to_string_lossy().into_owned()), Condition::User(Token::own()?.user()?)])
}
