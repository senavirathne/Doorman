//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::net::IpAddr;
use std::path::Path;
use std::{env, io};

use super::copies::{Others, Outline};
use super::filter::{Condition, Direction, Filters, Verdict};
use super::network;
use super::run::{Settings, nobody};
use crate::log;
use crate::name_servers::QUESTIONS;
use crate::others::Exit;
use crate::routes::{Prefix, Route, on_their_own, own_networks};

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    address: IpAddr,
    /// What others say about connections through Doorman.
    rules: Option<Set<Outline>>,
    exceptions: Option<Set<Situation>>,
}

/// Filters, and what they were made from. They stay until that changes.
struct Set<T> {
    source: T,
    group: u128,
    filters: Filters,
}

/// What the other filters depend on.
#[derive(Clone, PartialEq)]
struct Situation {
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
}

/// The highest level decides.
mod level {
    /// How Doorman finds out whether somebody else blocks the way.
    pub const QUESTION: u8 = 15;
    pub const WITHIN_THIS_PC: u8 = 14;
    pub const BLOCKED_APPS: u8 = 13;
    pub const RULES_OF_OTHERS: u8 = 12;
    pub const EXCEPTIONS: u8 = 11;
    pub const ALL_THE_REST: u8 = 1;
}

impl<'a> Guard<'a> {
    /// The adapter has this address.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr) -> Self {
        Self { settings, adapter, address, rules: None, exceptions: None }
    }

    /// Without Doorman, connections would leave over these exits.
    pub fn update(
        &mut self,
        routes: &[Route],
        mut name_servers: Vec<IpAddr>,
        exits: [Vec<Exit>; 2],
    ) -> io::Result<Access> {
        let (group, comes_first) = Filters::take_place()?;
        let others = Others::read()?;
        let rules = others.rules(&exits);
        let source = rules.outline();
        if !self.rules.as_ref().is_some_and(|before| before.group == group && before.source == source) {
            let filters = Filters::of_doorman(group, self.rules.as_ref().map(|before| &before.filters))?;
            rules.add_to(&filters, level::RULES_OF_OTHERS, self.adapter)?;
            self.rules = Some(Set { source, group, filters }); // the ones before go now, all at once
            log!("rules of others\t{rules}");
        }
        name_servers.sort();
        let mut situation = Situation {
            own_networks: own_networks(routes),
            vpn_servers: on_their_own(routes),
            name_servers,
            are_rules_complete: rules.are_complete(),
            comes_first,
            is_shut_out: self.exceptions.as_ref().is_some_and(|before| before.source.is_shut_out),
        };
        self.adapt_to(group, situation.clone())?;
        situation.is_shut_out = network::is_refused(nobody(self.address));
        self.adapt_to(group, situation.clone())?;
        Ok(self.access(&situation))
    }

    fn access(&self, situation: &Situation) -> Access {
        match (situation.is_shut_out, self.settings.is_strict) {
            (false, _) => Access::Open,
            (true, false) => Access::Aside,
            (true, true) => Access::Closed,
        }
    }

    fn adapt_to(&mut self, group: u128, situation: Situation) -> io::Result<()> {
        if self.exceptions.as_ref().is_some_and(|before| before.group == group && before.source == situation) {
            return Ok(());
        }
        let filters = Filters::of_doorman(group, self.exceptions.as_ref().map(|before| &before.filters))?;
        let question = [Condition::Through(self.adapter), own_program()?];
        let permit = if situation.are_rules_complete { Verdict::PermitForGood } else { Verdict::Permit };
        filters.add(permit, level::QUESTION, Direction::Out, &question)?;
        filters.add(Verdict::PermitForGood, level::QUESTION, Direction::In, &question)?;
        self.fill(&filters, &situation)?;
        if self.settings.is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let without_names = Situation { name_servers: Vec::new(), ..situation.clone() };
            Filters::replace_lasting(group, |filters| self.fill(filters, &without_names))?;
        }
        self.exceptions = Some(Set { source: situation, group, filters });
        Ok(())
    }

    /// Everything has to go through Doorman, except for this.
    fn fill(&self, filters: &Filters, situation: &Situation) -> io::Result<()> {
        let add = |verdict, level, conditions: &[Condition]| filters.add(verdict, level, Direction::Out, conditions);
        let except = |conditions: &[Condition]| add(Verdict::Permit, level::EXCEPTIONS, conditions);
        add(Verdict::Permit, level::WITHIN_THIS_PC, &[Condition::WithinThisPc])?;
        for app in &self.settings.rules.blocked_apps {
            add(Verdict::Block, level::BLOCKED_APPS, &[Condition::App(app.clone())])?;
        }
        except(&[own_program()?])?;
        for prefix in &self.settings.only {
            add(Verdict::Block, level::ALL_THE_REST, &[Condition::To(*prefix)])?;
        }
        if self.settings.only.is_empty() {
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
            if self.access(situation) != Access::Aside {
                add(Verdict::Block, level::ALL_THE_REST, &[])?;
            }
        }
        Ok(())
    }
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
}
