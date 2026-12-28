//! What the trial does with connections. In the app, Doorman's own rules decide.

use crate::{Hostname, SpeedLimit};

#[derive(Clone, Debug, Default)]
pub struct Rules {
    /// The paths of programs.
    pub blocked_apps: Vec<String>,
    pub blocked_sites: Vec<String>,
    pub limits: Vec<SpeedLimit>,
}

impl Rules {
    pub fn blocks(&self, site: Option<&Hostname>) -> bool {
        site.is_some_and(|site| self.blocked_sites.iter().any(|blocked| site.is_of(blocked)))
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
