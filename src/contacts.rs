//! Whom apps have contacted, as far as the log reaches back.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::companies::maker;
use crate::report::cell;
use crate::{
    Action, Advice, AppPath, Connection, Destination, Explanation, LoggedConnection, Moment, Ownership, Role, Rules,
    Signatures, Signer, Source,
};

/// All connections of an app to a host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub app: AppPath,
    pub signatures: Signatures,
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
    /// Whether Doorman would block it now.
    pub is_blocked: bool,
}

/// What a host is to an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relation {
    /// It is for ads, statistics or reports of errors, whoever it belongs to.
    Collector,
    Maker,
    Other,
    /// Nobody says what it is for, or whose it is.
    Unknown,
}

impl Contact {
    /// Everything in a log, the latest contact first. The rules are those that apply now, and `are_blocked` says for each
    /// connection whether Doorman would block it.
    pub fn all(
        log: &[LoggedConnection],
        rules: &Rules,
        are_blocked: impl FnOnce(&[Connection]) -> Vec<bool>,
    ) -> Vec<Self> {
        let mut places = HashMap::<(AppPath, Destination), Vec<&LoggedConnection>>::new();
        for line in log {
            places.entry((line.program.bundle(), line.place())).or_default().push(line);
        }
        let mut contacts: Vec<(Self, Connection)> =
            places.into_iter().map(|((app, to), lines)| Self::of(app, to, &lines, rules)).collect();
        contacts.sort_by_key(|(contact, _)| Reverse(contact.latest));
        let (mut contacts, connections): (Vec<Self>, Vec<Connection>) = contacts.into_iter().unzip();
        for (contact, is_blocked) in contacts.iter_mut().zip(are_blocked(&connections)) {
            contact.is_blocked = is_blocked;
        }
        contacts
    }

    /// What Doorman has just let through or blocked.
    pub(crate) fn of_line(line: &LoggedConnection, rules: &Rules) -> Self {
        let (contact, _) = Self::of(line.program.bundle(), line.place(), &[line], rules);
        Self { is_blocked: line.action == Action::Block, ..contact }
    }

    /// With the latest connection.
    fn of(app: AppPath, to: Destination, lines: &[&LoggedConnection], rules: &Rules) -> (Self, Connection) {
        let latest = *lines.iter().max_by_key(|line| line.start).expect("it has connected");
        let mut signatures = Signatures::default();
        for (start, signer) in lines.iter().filter_map(|line| Some((line.start, line.signer.as_ref()?))) {
            signatures.add(start, signer);
        }
        let blocked = || lines.iter().filter(|line| line.action == Action::Block);
        // The last answer of macOS counts, even if it couldn't check the connection that was blocked.
        let explain = |line: &LoggedConnection| {
            Explanation::of(&LoggedConnection { signer: signatures.signer().cloned(), ..line.clone() }, rules)
        };
        let contact = Self {
            ownership: Ownership::of(signatures.signer(), latest.host.as_ref()),
            role: latest.host.as_ref().and_then(Role::of),
            allowed: lines.len() - blocked().count(),
            blocked: blocked().count(),
            sent: lines.iter().map(|line| line.sent).sum(),
            received: lines.iter().map(|line| line.received).sum(),
            first: lines.iter().map(|line| line.start).min().unwrap_or(latest.start),
            latest: latest.start,
            block: blocked().max_by_key(|line| line.start).map(|line| explain(line)),
            is_blocked: false,
            app,
            signatures,
            to,
        };
        (contact, latest.connection())
    }

    pub fn relation(&self) -> Relation {
        match self.ownership {
            _ if self.role.is_some_and(|(role, _)| role.is_optional()) => Relation::Collector,
            Ownership::Same(_) | Ownership::Probably => Relation::Maker,
            Ownership::Other(_) => Relation::Other,
            Ownership::Rented(_) | Ownership::Unknown => Relation::Unknown,
        }
    }

    /// Who made the app, as its certificate says.
    pub fn maker(&self) -> String {
        maker(self.signatures.signer())
    }

    /// What people call whoever has the host, or the host itself.
    pub fn name(&self) -> String {
        self.ownership.company().map_or_else(|| self.to.label(), str::to_string)
    }

    /// Its cells in the table for a spreadsheet or an AI.
    fn cells(&self) -> [String; 15] {
        let relation = match self.relation() {
            Relation::Collector => "collects data",
            Relation::Maker => "maker of the app",
            Relation::Other => "other company",
            Relation::Unknown => "unknown",
        };
        let source = self.role.map(|(_, source)| match source {
            Source::Company(_, page) => page,
            Source::PublicLists => "public lists",
            Source::Name => "only its name",
        });
        let cause = self.block.as_ref().map(|block| block.cause.to_string());
        let advice = self.block.as_ref().map(|block| match block.advice {
            Advice::Keep => "keep blocked",
            Advice::Fine => "fine",
            Advice::Review => "may be a mistake",
            Advice::OwnChoice => "own choice",
            Advice::Unclear => "unclear",
        });
        [
            self.app.to_string(),
            self.signatures.signer().map(Signer::label).unwrap_or_default(),
            self.to.to_string(),
            self.ownership.company().unwrap_or_default().to_string(),
            relation.to_string(),
            self.role.map(|(role, _)| role.purpose()).unwrap_or_default().to_string(),
            source.unwrap_or_default().to_string(),
            self.allowed.to_string(),
            self.sent.to_string(),
            self.received.to_string(),
            self.blocked.to_string(),
            cause.unwrap_or_default(),
            advice.unwrap_or_default().to_string(),
            self.first.to_string(),
            self.latest.to_string(),
        ]
    }
}

/// A line for each contact.
pub fn contacts_csv(contacts: &[Contact]) -> String {
    const TITLES: &str = "app,signed by,host,company,relation,purpose,who says so,connections,sent bytes,\
                          received bytes,blocked,blocked by,advice,first,last";
    let lines = contacts.iter().map(|contact| contact.cells().map(cell).join(",") + "\n");
    format!("{TITLES}\n{}", lines.collect::<String>())
}
