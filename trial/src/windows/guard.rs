//! Lets nothing go around Doorman, except for what a PC needs for its own network and for its VPNs.

use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;
use std::{env, io};

use super::filter::{Condition, Direction, Filters, Verdict};
use super::run::{Settings, next};
use crate::name_servers::QUESTIONS;
use crate::routes::{Prefix, Route, on_their_own, own_networks};

pub struct Guard<'a> {
    settings: &'a Settings,
    adapter: u64,
    address: IpAddr,
    exceptions: Exceptions,
    filters: Option<Filters>,
    /// Whether nobody else's filters can block what Doorman permits for good.
    comes_first: bool,
}

/// Where apps may go without Doorman. That changes with the network.
#[derive(Clone, Default, PartialEq)]
struct Exceptions {
    own_networks: Vec<Prefix>,
    vpn_servers: Vec<IpAddr>,
    /// Windows asks each of them through the adapter that it belongs to, such as one of a company's VPN.
    name_servers: Vec<IpAddr>,
    /// While Doorman steps aside.
    everywhere: bool,
}

impl<'a> Guard<'a> {
    /// The adapter has this address.
    pub fn new(settings: &'a Settings, adapter: u64, address: IpAddr) -> Self {
        Self { settings, adapter, address, exceptions: Exceptions::default(), filters: None, comes_first: false }
    }

    /// Returns whether Doorman has to step aside, because somebody else's filters block what goes to it. That is for a VPN
    /// whose kill switch came first. Without Doorman, the internet goes on through this VPN. In strict mode, nothing gets
    /// out instead.
    pub fn update(&mut self, routes: &[Route], mut name_servers: Vec<IpAddr>) -> io::Result<bool> {
        name_servers.sort();
        let exceptions = Exceptions {
            own_networks: own_networks(routes),
            vpn_servers: on_their_own(routes),
            name_servers,
            everywhere: !self.settings.is_strict && !self.comes_first && is_blocked(self.address),
        };
        // The first place gets free when the VPN ends.
        if self.comes_first && exceptions == self.exceptions {
            return Ok(false);
        }
        let (mut filters, comes_first) = Filters::of_doorman()?;
        let to_doorman = [Condition::Through(self.adapter), own_program()?];
        filters.add(Verdict::PermitForGood, 15, Direction::In, &to_doorman)?;
        self.fill(&mut filters, &exceptions, true)?;
        self.filters = Some(filters); // the old ones only end now
        self.comes_first = comes_first;
        if self.settings.is_strict {
            // Without Doorman, nobody can use the address of a site, so nobody has to ask for it.
            let exceptions = Exceptions { name_servers: Vec::new(), ..exceptions.clone() };
            Filters::replace_lasting(|filters| self.fill(filters, &exceptions, false))?;
        }
        self.exceptions = exceptions;
        Ok(self.exceptions.everywhere)
    }

    /// While Doorman doesn't run, only the exceptions are left.
    fn fill(&self, filters: &mut Filters, exceptions: &Exceptions, is_running: bool) -> io::Result<()> {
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
            for network in &exceptions.own_networks {
                add(Verdict::Permit, 10, &[Condition::To(*network)])?;
            }
            // From the start, because Windows doesn't tell a program when its packet gets blocked. A VPN then waits for
            // seconds until it sends the next one.
            for vpn in self.settings.vpns.iter().filter(|vpn| Path::new(vpn).exists()) {
                add(Verdict::Permit, 10, &[Condition::App(vpn.clone())])?;
            }
            for server in &exceptions.vpn_servers {
                add(Verdict::Permit, 10, &[Condition::To(Prefix::only(*server))])?;
            }
            for server in &exceptions.name_servers {
                add(Verdict::Permit, 10, &[Condition::To(Prefix::only(*server)), Condition::ToPort(QUESTIONS)])?;
            }
            if !exceptions.everywhere {
                add(Verdict::Block, 1, &[])?;
            }
        }
        Ok(())
    }
}

/// Whether somebody blocks connections through the adapter with this address. Then Windows refuses them at once. Else
/// nobody answers.
fn is_blocked(address: IpAddr) -> bool {
    let nobody = SocketAddr::new(next(address), 9);
    let result = TcpStream::connect_timeout(&nobody, Duration::from_millis(10));
    matches!(result, Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
}

fn own_program() -> io::Result<Condition> {
    Ok(Condition::App(env::current_exe()?.to_string_lossy().into_owned()))
}
