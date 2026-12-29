//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::net::{IpAddr, TcpStream};
use std::path::Path;
use std::time::Duration;
use std::{env, io};

use super::filter::{Condition, Direction, Filters, Verdict};
use super::run::{Settings, nobody};
use super::ways::WINDOWS_SERVICES;
use crate::name_servers::QUESTIONS;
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
    /// Whether a kill switch blocks the way to Doorman.
    is_shut_out: bool,
    /// Whether nobody else's filters can block what Doorman permits for good.
    comes_first: bool,
}

/// How apps get to Doorman.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Others can still block it for an app, such as Windows' own firewall.
    Normal,
    /// Nobody can block it. That is only for while a kill switch is on, which still applies to what Doorman sends.
    ForGood,
    /// A kill switch came first. So Doorman steps aside, and the internet goes on through the VPN.
    Aside,
    /// The same in strict mode. Nothing gets out.
    Closed,
}

impl<'a> Guard<'a> {
    /// The adapter has this address.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr) -> Self {
        Self { settings, adapter, address, situation: Situation::default(), filters: None }
    }

    pub fn update(&mut self, routes: &[Route], mut name_servers: Vec<IpAddr>) -> io::Result<Access> {
        name_servers.sort();
        let mut situation = Situation {
            own_networks: own_networks(routes),
            vpn_servers: on_their_own(routes),
            name_servers,
            is_shut_out: is_blocked(self.address),
            comes_first: self.situation.comes_first,
        };
        // Until Doorman has the first place, it tries again. The place gets free when a VPN ends.
        if situation.comes_first && situation == self.situation {
            return Ok(self.access(&situation));
        }
        let (mut filters, comes_first) = Filters::of_doorman()?;
        situation.comes_first = comes_first;
        let to_doorman = [Condition::Through(self.adapter), own_program()?];
        filters.add(Verdict::PermitForGood, 15, Direction::In, &to_doorman)?;
        self.fill(&mut filters, &situation, true)?;
        if self.settings.is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let situation = Situation { name_servers: Vec::new(), ..situation.clone() };
            filters.replace_lasting(|filters| self.fill(filters, &situation, false))?;
        }
        self.filters = Some(filters); // the old ones only end now
        self.situation = situation;
        Ok(self.access(&self.situation))
    }

    fn access(&self, situation: &Situation) -> Access {
        match (situation.is_shut_out, situation.comes_first) {
            (false, _) => Access::Normal,
            (true, true) => Access::ForGood,
            (true, false) if self.settings.is_strict => Access::Closed,
            (true, false) => Access::Aside,
        }
    }

    /// While Doorman doesn't run, only the exceptions are left.
    fn fill(&self, filters: &mut Filters, situation: &Situation, is_running: bool) -> io::Result<()> {
        let access = self.access(situation);
        let mut add =
            |verdict, weight, conditions: &[Condition]| filters.add(verdict, weight, Direction::Out, conditions);
        add(Verdict::Permit, 15, &[own_program()?])?;
        add(Verdict::Permit, 14, &[Condition::WithinThisPc])?;
        for app in &self.settings.rules.blocked_apps {
            add(Verdict::Block, 13, &[Condition::App(app.clone())])?;
        }
        if is_running {
            let verdict = if access == Access::ForGood { Verdict::PermitForGood } else { Verdict::Permit };
            add(verdict, 11, &[Condition::Through(self.adapter)])?;
            // Some VPNs only block the questions for the addresses of sites, on all adapters but their own. Windows asks
            // for all apps, and what Doorman then sends can still be blocked.
            let windows = Condition::App(WINDOWS_SERVICES.to_string());
            add(
                Verdict::PermitForGood,
                12,
                &[Condition::Through(self.adapter), windows, Condition::ToPort(QUESTIONS)],
            )?;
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
            if access != Access::Aside {
                add(Verdict::Block, 1, &[])?;
            }
        }
        Ok(())
    }
}

/// Whether somebody blocks what this program sends through the adapter with this address, such as a kill switch. Then
/// Windows refuses the connection at once. Else nobody answers. Doorman's own filters only have a permission for this
/// program that others can overrule, so they don't change the answer.
fn is_blocked(address: IpAddr) -> bool {
    let result = TcpStream::connect_timeout(&nobody(address), Duration::from_millis(10));
    matches!(result, Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
}
