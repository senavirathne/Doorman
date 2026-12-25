//! Whom apps have contacted, as far as the log reaches back.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::{
    Action, AppPath, Destination, Explanation, LoggedConnection, Moment, Ownership, Role, Rules, Signer, Source,
};

/// All connections of an app to a host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub app: AppPath,
    pub signer: Option<Signer>,
    /// The host with all its ports, or an address without a name.
    pub to: Destination,
    pub ownership: Ownership,
    /// What the host is for, and who says so. None if nobody does.
    pub role: Option<(Role, Source)>,
    /// How often Doorman has let it through, and how often it hasn't.
    pub allowed: usize,
    pub blocked: usize,
    pub sent: u64,
    pub received: u64,
    pub first: Moment,
    pub latest: Moment,
    /// Of the latest connection that Doorman has blocked. None if it hasn't blocked any.
    pub block: Option<Explanation>,
}

impl Contact {
    /// Everything in a log, the latest contact first. The rules are those that apply now.
    pub fn all(log: &[LoggedConnection], rules: &Rules) -> Vec<Self> {
        let mut places = HashMap::<(AppPath, Destination), Vec<&LoggedConnection>>::new();
        for line in log {
            places.entry((line.program.bundle(), line.place())).or_default().push(line);
        }
        let mut contacts: Vec<Self> =
            places.into_iter().map(|((app, to), lines)| Self::of(app, to, &lines, rules)).collect();
        contacts.sort_by_key(|contact| Reverse(contact.latest));
        contacts
    }

    fn of(app: AppPath, to: Destination, lines: &[&LoggedConnection], rules: &Rules) -> Self {
        let latest = *lines.iter().max_by_key(|line| line.start).expect("it has connected");
        let signer = lines.iter().filter(|line| line.signer.is_some()).max_by_key(|line| line.start);
        let signer = signer.and_then(|line| line.signer.clone());
        let blocked = || lines.iter().filter(|line| line.action == Action::Block);
        Self {
            ownership: Ownership::of(signer.as_ref(), latest.host.as_ref()),
            role: latest.host.as_ref().and_then(Role::of),
            allowed: lines.len() - blocked().count(),
            blocked: blocked().count(),
            sent: lines.iter().map(|line| line.sent).sum(),
            received: lines.iter().map(|line| line.received).sum(),
            first: lines.iter().map(|line| line.start).min().unwrap_or(latest.start),
            latest: latest.start,
            block: blocked().max_by_key(|line| line.start).map(|line| Explanation::of(line, rules)),
            app,
            signer,
            to,
        }
    }
}
