//! Lets nothing go around Doorman, except for what a PC needs for its own network.

use std::net::IpAddr;
use std::{env, io};

use super::filter::{Condition, Direction, Filters, Verdict};
use super::run::Settings;
use crate::name_servers::QUESTIONS;
use crate::routes::{Prefix, Route, own_networks};

/// Each group of filters has the next number, so that the new ones begin before the old ones end.
const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5ea000;

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    networks: Vec<Prefix>,
    name_servers: Vec<IpAddr>,
    filters: Option<Filters>,
    count: u128,
}

impl<'a> Guard<'a> {
    pub fn new(settings: &'a Settings, adapter: u64) -> Self {
        Self { settings, adapter, networks: Vec::new(), name_servers: Vec::new(), filters: None, count: 0 }
    }

    /// The own network is another one at another place.
    pub fn update(&mut self, routes: &[Route], mut name_servers: Vec<IpAddr>) -> io::Result<()> {
        let networks = own_networks(routes);
        name_servers.sort();
        if self.filters.is_some() && networks == self.networks && name_servers == self.name_servers {
            return Ok(());
        }
        let mut filters = Filters::while_running(FILTERS + self.count)?;
        self.count += 1;
        let to_doorman = [Condition::Through(self.adapter), own_program()?];
        filters.add(Verdict::PermitForGood, 15, Direction::In, &to_doorman)?;
        self.fill(&mut filters, &networks, &name_servers, true)?;
        self.filters = Some(filters);
        if self.settings.is_strict {
            Filters::replace_lasting(|filters| self.fill(filters, &networks, &[], false))?;
        }
        self.networks = networks;
        self.name_servers = name_servers;
        Ok(())
    }

    /// While Doorman doesn't run, only the own network is left.
    fn fill(
        &self,
        filters: &mut Filters,
        networks: &[Prefix],
        name_servers: &[IpAddr],
        is_running: bool,
    ) -> io::Result<()> {
        let mut add =
            |verdict, weight, conditions: &[Condition]| filters.add(verdict, weight, Direction::Out, conditions);
        add(Verdict::Permit, 15, &[own_program()?])?;
        add(Verdict::Permit, 14, &[Condition::WithinThisPc])?;
        for app in &self.settings.rules.blocked_apps {
            add(Verdict::Block, 13, &[Condition::App(app.clone())])?;
        }
        if is_running {
            add(Verdict::PermitForGood, 12, &[Condition::Through(self.adapter)])?;
        }
        for app in &self.settings.around {
            add(Verdict::Permit, 11, &[Condition::App(app.clone())])?;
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
            for network in networks {
                add(Verdict::Permit, 10, &[Condition::To(*network)])?;
            }
            // Windows asks each server through the adapter that it belongs to, such as one of a company's VPN.
            for server in name_servers {
                add(Verdict::Permit, 10, &[Condition::To(Prefix::only(*server)), Condition::ToPort(QUESTIONS)])?;
            }
            add(Verdict::Block, 1, &[])?;
        }
        Ok(())
    }
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
}
