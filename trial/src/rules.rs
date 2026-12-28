//! What the trial does with connections. In the app, Doorman's own rules decide.

use crate::{Hostname, SpeedLimit};

/// Browsers send these in place of the encrypted names of other sites (ECH).
const STAND_INS: [&str; 1] = ["cloudflare-ech.com"];

/// None if the name says nothing about the site.
pub fn known(site: Option<Hostname>) -> Option<Hostname> {
    site.filter(|site| !STAND_INS.contains(&site.to_string().as_str()))
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    /// The paths of programs.
    pub blocked_apps: Vec<String>,
    pub blocked_sites: Vec<String>,
    /// For connections that don't say which site they want.
    pub blocks_unknown: bool,
    pub limits: Vec<SpeedLimit>,
}

impl Rules {
    pub fn blocks(&self, site: Option<&Hostname>) -> bool {
        site.map_or(self.blocks_unknown, |site| self.blocked_sites.iter().any(|blocked| site.is_of(blocked)))
    }

    /// A limit can be for a site, or for a program.
    pub fn limits_for(&self, app: Option<&str>, site: Option<&Hostname>) -> Vec<&SpeedLimit> {
        let is_for = |limit: &&SpeedLimit| {
            site.is_some_and(|site| site.is_of(&limit.what))
                || app.is_some_and(|app| app.eq_ignore_ascii_case(&limit.what))
        };
        self.limits.iter().filter(is_for).collect()
    }
}
