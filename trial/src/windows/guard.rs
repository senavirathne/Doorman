//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::net::IpAddr;
use std::path::Path;
use std::{env, io};

use super::copies::Others;
use super::filter::{Condition, Direction, Filters, Place, Verdict};
use super::network;
use super::run::{Settings, nobody};
use crate::name_servers::QUESTIONS;
use crate::others::Exit;
use crate::routes::{Prefix, Route, on_their_own, own_networks};

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    address: IpAddr,
    situation: Situation,
    filters: Option<Filters>,
}

/// What the filters depend on.
#[derive(Clone, Default, PartialEq)]
struct Situation {
    /// Apps may go to all of these without Doorman.
    own_networks: Vec<Prefix>,
    vpn_servers: Vec<IpAddr>,
    /// Windows asks each of them through the adapter that it belongs to, such as one of a company's VPN.
    name_servers: Vec<IpAddr>,
    /// The filters that others have, and the adapters that these are about, for IPv4 and IPv6.
    others: Vec<u64>,
    exits: [Vec<Exit>; 2],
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

impl<'a> Guard<'a> {
    /// The adapter has this address.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr) -> Self {
        Self { settings, adapter, address, situation: Situation::default(), filters: None }
    }

    /// Without Doorman, connections would leave over these exits.
    pub fn update(
        &mut self,
        routes: &[Route],
        mut name_servers: Vec<IpAddr>,
        exits: [Vec<Exit>; 2],
    ) -> io::Result<Access> {
        name_servers.sort();
        let comes_first = Filters::take_places()?;
        let others = Others::read()?;
        let mut situation = Situation {
            own_networks: own_networks(routes),
            vpn_servers: on_their_own(routes),
            name_servers,
            others: others.numbers(),
            exits,
            comes_first,
            is_shut_out: self.situation.is_shut_out,
        };
        self.adapt_to(&situation, &others)?;
        situation.is_shut_out = network::is_refused(nobody(self.address));
        self.adapt_to(&situation, &others)?;
        Ok(self.access())
    }

    fn access(&self) -> Access {
        match (self.situation.is_shut_out, self.settings.is_strict) {
            (false, _) => Access::Open,
            (true, false) => Access::Aside,
            (true, true) => Access::Closed,
        }
    }

    fn adapt_to(&mut self, situation: &Situation, others: &Others) -> io::Result<()> {
        if *situation == self.situation && self.filters.is_some() {
            return Ok(());
        }
        self.situation = situation.clone();
        let mut filters = Filters::of_doorman()?;
        filters.go_to(Place::First);
        // This is how Doorman finds out whether somebody who comes before it blocks the way.
        let question = [Condition::Through(self.adapter), own_program()?];
        filters.add(Verdict::PermitForGood, 15, Direction::Out, &question)?;
        for app in &self.settings.rules.blocked_apps {
            filters.add(Verdict::Block, 13, Direction::Out, &[Condition::App(app.clone())])?;
        }
        others.copy(&mut filters, self.adapter, &situation.exits)?;
        filters.go_to(Place::Last);
        filters.add(Verdict::PermitForGood, 15, Direction::In, &question)?;
        // If Doorman can't copy all that others have, they keep the last word themselves.
        let verdict = if others.can_be_copied() { Verdict::PermitForGood } else { Verdict::Permit };
        filters.add(verdict, 15, Direction::Out, &[Condition::Through(self.adapter)])?;
        self.fill(&mut filters, situation)?;
        filters.commit()?;
        if self.settings.is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let mut lasting = Filters::lasting()?;
            self.fill(&mut lasting, &Situation { name_servers: Vec::new(), ..situation.clone() })?;
            lasting.commit()?;
        }
        self.filters = Some(filters); // the old ones only end now
        Ok(())
    }

    /// Everything has to go through Doorman, except for this.
    fn fill(&self, filters: &mut Filters, situation: &Situation) -> io::Result<()> {
        let mut add =
            |verdict, weight, conditions: &[Condition]| filters.add(verdict, weight, Direction::Out, conditions);
        add(Verdict::Permit, 14, &[own_program()?])?;
        add(Verdict::Permit, 13, &[Condition::WithinThisPc])?;
        for app in &self.settings.rules.blocked_apps {
            add(Verdict::Block, 12, &[Condition::App(app.clone())])?; // also for while Doorman doesn't run
        }
        for prefix in &self.settings.only {
            add(Verdict::Block, 1, &[Condition::To(*prefix)])?;
        }
        if self.settings.only.is_empty() {
            const UDP: u8 = 17;
            for icmp in [1, 58] {
                add(Verdict::Permit, 10, &[Condition::Protocol(icmp)])?; // pings, which Windows sends for Doorman
            }
            for port in [67, 547] {
                add(Verdict::Permit, 10, &[Condition::Protocol(UDP), Condition::ToPort(port)])?; // the own address (DHCP)
            }
            for network in &situation.own_networks {
                add(Verdict::Permit, 10, &[Condition::To(*network)])?;
            }
            // From the start, because Windows doesn't tell a program when its packet gets blocked. A VPN then waits for
            // seconds until it sends the next one.
            for vpn in self.settings.vpns.iter().filter(|vpn| Path::new(vpn).exists()) {
                add(Verdict::Permit, 10, &[Condition::App(vpn.clone())])?;
            }
            for server in &situation.vpn_servers {
                add(Verdict::Permit, 10, &[Condition::To(Prefix::only(*server))])?;
            }
            for server in &situation.name_servers {
                add(Verdict::Permit, 10, &[Condition::To(Prefix::only(*server)), Condition::ToPort(QUESTIONS)])?;
            }
            if self.access() != Access::Aside {
                add(Verdict::Block, 1, &[])?;
            }
        }
        Ok(())
    }
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
}
