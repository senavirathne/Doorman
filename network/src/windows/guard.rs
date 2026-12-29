//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::Path;
use std::time::Instant;
use std::{env, io};

use super::copies::{Copies, Others};
use super::filter::{Condition, Direction, Filters, Verdict};
use super::interfaces;
use super::network::{Settings, nobody};
use super::user::own_user;
use crate::log;
use crate::name_servers::QUESTIONS;
use crate::others::Exit;
use crate::packet::Ends;
use crate::routes::{Prefix, Route, on_their_own, own_networks};

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    address: IpAddr,
    /// What others say about connections through Doorman.
    copies: Option<Copies>,
    /// All other filters, and what they were made from.
    own: Option<(Situation, Filters)>,
    /// Whether nothing restricts apps for sure. After a crash in strict mode, there can be filters from before.
    is_open: bool,
}

/// What the other filters depend on.
#[derive(Clone, PartialEq)]
struct Situation {
    /// Doorman's own one.
    group: u128,
    /// Apps may go to all of these without Doorman.
    own_networks: Vec<Prefix>,
    vpn_servers: Vec<IpAddr>,
    /// Windows asks each of them through the adapter that it belongs to, such as one of a company's VPN.
    name_servers: Vec<IpAddr>,
    /// Whether Doorman knows all that others block. Else they have to keep the last word themselves.
    are_rules_complete: bool,
    comes_first: bool,
    /// Whether somebody blocks the way to Doorman.
    is_shut_out: bool,
    /// The paths of the programs that may not use the network at all.
    blocked_apps: BTreeSet<String>,
    /// These connections were open before Doorman's restrictions. They may go on.
    older: BTreeSet<Ends>,
}

/// How apps get to Doorman.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Each app that others let through.
    Open,
    /// Somebody blocks the way, such as a kill switch that came first. So Doorman steps aside, and only blocks apps. The
    /// internet goes on as without it.
    Aside,
    /// The same in strict mode. Nothing gets out.
    Closed,
    /// Nobody needs Doorman now. Only the connections that are open already stay here, for IPv4 and IPv6.
    Off { stay: [bool; 2] },
}

/// The highest level decides.
mod level {
    /// How Doorman finds out whether somebody else blocks the way.
    pub const QUESTION: u8 = 15;
    pub const WITHIN_THIS_PC: u8 = 14;
    pub const BLOCKED_APPS: u8 = 13;
    /// And the one above it.
    pub const RULES_OF_OTHERS: u8 = 11;
    pub const EXCEPTIONS: u8 = 10;
    pub const ALL_THE_REST: u8 = 1;
}

impl<'a> Guard<'a> {
    /// The adapter has this address.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr) -> Self {
        Self { settings, adapter, address, copies: None, own: None, is_open: false }
    }

    /// Without Doorman, connections would leave over these exits.
    pub fn update(
        &mut self,
        blocked_apps: BTreeSet<String>,
        older: BTreeSet<Ends>,
        routes: &[Route],
        mut name_servers: Vec<IpAddr>,
        exits: [Vec<Exit>; 2],
    ) -> io::Result<Access> {
        let (group, comes_first) = Filters::take_place()?;
        let are_rules_complete = self.update_copies(group, exits)?;
        name_servers.sort();
        let mut situation = Situation {
            group,
            own_networks: own_networks(routes),
            vpn_servers: on_their_own(routes),
            name_servers,
            are_rules_complete,
            comes_first,
            is_shut_out: self.own.as_ref().is_some_and(|(before, _)| before.is_shut_out),
            blocked_apps,
            older,
        };
        self.adapt_to(&situation)?;
        situation.is_shut_out = interfaces::is_refused(nobody(self.address));
        self.adapt_to(&situation)?;
        Ok(self.access(&situation))
    }

    /// Whether nothing restricts apps right now, as far as Doorman knows.
    pub fn is_open(&self) -> bool {
        self.own.is_none()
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

    fn access(&self, situation: &Situation) -> Access {
        match (situation.is_shut_out, self.settings.is_strict) {
            (false, _) => Access::Open,
            (true, false) => Access::Aside,
            (true, true) => Access::Closed,
        }
    }

    fn adapt_to(&mut self, situation: &Situation) -> io::Result<()> {
        if self.own.as_ref().is_some_and(|(before, _)| before == situation) {
            return Ok(());
        }
        self.is_open = false;
        let filters = Filters::of_doorman(situation.group, self.own.as_ref().map(|(_, filters)| filters))?;
        let [program, user] = own_service()?;
        let question = [Condition::Through(self.adapter), program, user];
        let permit = if situation.are_rules_complete { Verdict::PermitForGood } else { Verdict::Permit };
        filters.add(permit, level::QUESTION, Direction::Out, &question)?;
        filters.add(Verdict::PermitForGood, level::QUESTION, Direction::In, &question)?;
        self.fill(&filters, situation)?;
        if self.settings.is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let lasting = Situation { name_servers: Vec::new(), older: BTreeSet::new(), ..situation.clone() };
            Filters::replace_lasting(situation.group, |filters| self.fill(filters, &lasting))?;
        } else if self.own.is_none() {
            Filters::remove_lasting()?; // it could have been strict before
        }
        self.own = Some((situation.clone(), filters)); // the ones before go now, all at once
        Ok(())
    }

    /// Everything has to go through Doorman, except for this.
    fn fill(&self, filters: &Filters, situation: &Situation) -> io::Result<()> {
        let add = |verdict, level, conditions: &[Condition]| filters.add(verdict, level, Direction::Out, conditions);
        let except = |conditions: &[Condition]| add(Verdict::Permit, level::EXCEPTIONS, conditions);
        add(Verdict::Permit, level::WITHIN_THIS_PC, &[Condition::WithinThisPc])?;
        for app in situation.blocked_apps.iter().filter(|app| Path::new(app).exists()) {
            add(Verdict::Block, level::BLOCKED_APPS, &[Condition::App(app.clone())])?;
        }
        except(&own_service()?)?;
        for prefix in &self.settings.only {
            add(Verdict::Block, level::ALL_THE_REST, &[Condition::To(*prefix)])?;
        }
        if self.settings.only.is_empty() {
            const TCP: u8 = 6;
            const UDP: u8 = 17;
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
            for Ends { source, destination } in &situation.older {
                let to = Condition::To(Prefix::only(destination.ip()));
                let ports = [Condition::FromPort(source.port()), Condition::ToPort(destination.port())];
                except(&[&[Condition::Protocol(TCP), to][..], &ports].concat())?;
            }
            if self.access(situation) != Access::Aside {
                add(Verdict::Block, level::ALL_THE_REST, &[])?;
            }
        }
        Ok(())
    }
}

/// Another user could run Doorman's program too, and have it do something else.
fn own_service() -> io::Result<[Condition; 2]> {
    Ok([Condition::App(env::current_exe()?.to_string_lossy().into_owned()), Condition::User(own_user()?)])
}
