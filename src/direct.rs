//! What the rules say about devices nearby, such as a phone in the same Wi-Fi. On Windows, what goes there doesn't pass
//! Doorman, so Windows' own filter has to decide. It knows programs, addresses and ports, but no names.

use crate::{Action, App, AppPath, Host, Range, Rule, Rules};

/// The first one that fits decides. If none does, the rules allow it or say nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NearbyRule {
    pub action: Action,
    /// None for every program.
    pub programs: Option<Vec<AppPath>>,
    /// None for every device nearby.
    pub range: Option<Range>,
    pub port: Option<u16>,
    /// Whether it is only for calls, games and everything else over UDP.
    pub is_for_calls: bool,
}

impl NearbyRule {
    fn of(rule: &Rule, programs: &[AppPath]) -> Option<Self> {
        let programs = match &rule.app {
            App::Any => None,
            app => Some(programs.iter().filter(|program| app.includes(program)).cloned().collect::<Vec<_>>()),
        };
        let (range, is_for_calls) = match &rule.destination.host {
            Host::Any => (None, false),
            Host::Calls => (None, true),
            Host::Address(address) => (Some(Range::new(*address, if address.is_ipv4() { 32 } else { 128 })?), false),
            Host::Range(range) => (Some(*range), false),
            Host::Name(_) | Host::Domain(_) | Host::Pattern(_) | Host::Site(_) => return None,
        };
        let concerns_nobody = programs.as_ref().is_some_and(Vec::is_empty);
        (!concerns_nobody).then_some(Self {
            action: rule.action,
            programs,
            range,
            port: rule.destination.port,
            is_for_calls,
        })
    }

    fn is_for_everything(&self) -> bool {
        self.programs.is_none() && self.range.is_none() && self.port.is_none() && !self.is_for_calls
    }
}

impl Rules {
    /// Whether they can block anything nearby, whatever programs run.
    pub(crate) fn restrict_nearby(&self) -> bool {
        let has_no_name = |host: &Host| matches!(host, Host::Any | Host::Calls | Host::Address(_) | Host::Range(_));
        self.iter().any(|rule| rule.action == Action::Block && has_no_name(&rule.destination.host))
    }

    /// Given the programs that run, and those of them that a blocklist is about.
    pub fn nearby(&self, programs: &[AppPath], listed: &[AppPath]) -> Vec<NearbyRule> {
        let mut rules: Vec<&Rule> = self.iter().collect();
        rules.sort_by_key(|rule| std::cmp::Reverse((rule.specificity(), rule.action)));
        let is_general = |rule: &&Rule| rule.app == App::Any && rule.destination.host == Host::Any;
        let (exact, general): (Vec<&Rule>, Vec<&Rule>) = rules.into_iter().partition(|rule| !is_general(rule));
        let only = |action, programs: Vec<AppPath>, is_for_calls| {
            let rule = NearbyRule { action, programs: Some(programs), range: None, port: None, is_for_calls };
            (rule.programs != Some(Vec::new())).then_some(rule)
        };
        let of = |rules: Vec<&Rule>| -> Vec<NearbyRule> {
            rules.into_iter().filter_map(|rule| NearbyRule::of(rule, programs)).collect()
        };
        let mut nearby = of(exact);
        nearby.extend(only(Action::Block, listed.to_vec(), false));
        for rule in of(general) {
            // An allow list often lacks the parts of Windows that keep the PC in its own network.
            if rule.action == Action::Block && rule.is_for_everything() {
                let parts = programs.iter().filter(|program| program.is_part_of_system()).cloned().collect();
                nearby.extend(only(Action::Allow, parts, true));
            }
            nearby.push(rule);
        }
        let last = nearby.iter().rposition(|rule| rule.action == Action::Block);
        nearby.truncate(last.map_or(0, |last| last + 1));
        nearby
    }
}
