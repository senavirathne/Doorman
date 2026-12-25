//! Whom apps have contacted, as far as the log reaches back.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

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

/// What the log says about each app and each host, while its connections come in one after the other. It takes little memory,
/// however many there are.
#[derive(Clone, Default)]
pub struct Tallies(HashMap<(AppPath, Destination), Tally>);

/// The connections of an app to a host so far.
#[derive(Clone)]
struct Tally {
    latest: LoggedConnection,
    /// The latest that Doorman has blocked.
    block: Option<LoggedConnection>,
    signatures: Signatures,
    allowed: usize,
    blocked: usize,
    sent: u64,
    received: u64,
    first: Moment,
}

impl Tallies {
    pub fn of(log: impl IntoIterator<Item = LoggedConnection>) -> Self {
        let mut tallies = Self::default();
        for line in log {
            tallies.add((line.program.bundle(), line.place()), Tally::of(line));
        }
        tallies
    }

    /// Both together. The other one can be about later days.
    pub(crate) fn with(mut self, later: Self) -> Self {
        later.0.into_iter().for_each(|(place, tally)| self.add(place, tally));
        self
    }

    fn add(&mut self, place: (AppPath, Destination), tally: Tally) {
        match self.0.entry(place) {
            Entry::Occupied(mut known) => known.get_mut().extend(tally),
            Entry::Vacant(new) => drop(new.insert(tally)),
        }
    }

    /// The latest contact comes first. The rules are those that apply now, and `are_blocked` says for each connection whether
    /// Doorman would block it.
    pub fn contacts(&self, rules: &Rules, are_blocked: impl FnOnce(&[Connection]) -> Vec<bool>) -> Vec<Contact> {
        let contact = |((app, to), tally): (&(AppPath, Destination), &Tally)| {
            (tally.contact(app.clone(), to.clone(), rules), tally.latest.connection())
        };
        let mut contacts: Vec<(Contact, Connection)> = self.0.iter().map(contact).collect();
        contacts.sort_by_key(|(contact, _)| Reverse(contact.latest));
        let (mut contacts, connections): (Vec<Contact>, Vec<Connection>) = contacts.into_iter().unzip();
        for (contact, is_blocked) in contacts.iter_mut().zip(are_blocked(&connections)) {
            contact.is_blocked = is_blocked;
        }
        contacts
    }

    /// Only this one.
    pub(crate) fn only(mut self, app: AppPath, to: Destination) -> Self {
        let place = (app, to);
        Self(self.0.remove(&place).map(|tally| (place, tally)).into_iter().collect())
    }
}

impl Tally {
    fn of(line: LoggedConnection) -> Self {
        let is_blocked = line.action == Action::Block;
        let mut signatures = Signatures::default();
        line.signer.iter().for_each(|signer| signatures.add(line.start, signer));
        Self {
            signatures,
            allowed: usize::from(!is_blocked),
            blocked: usize::from(is_blocked),
            sent: line.sent,
            received: line.received,
            first: line.start,
            block: is_blocked.then(|| line.clone()),
            latest: line,
        }
    }

    fn extend(&mut self, other: Self) {
        if other.latest.start >= self.latest.start {
            self.latest = other.latest;
        }
        if other.block.as_ref().map(|line| line.start) >= self.block.as_ref().map(|line| line.start) {
            self.block = other.block;
        }
        self.signatures.extend(&other.signatures);
        self.allowed += other.allowed;
        self.blocked += other.blocked;
        self.sent += other.sent;
        self.received += other.received;
        self.first = self.first.min(other.first);
    }

    fn contact(&self, app: AppPath, to: Destination, rules: &Rules) -> Contact {
        let signer = self.signatures.signer();
        // The last answer of macOS counts, even if it couldn't check the connection that was blocked.
        let explain = |line: &LoggedConnection| {
            Explanation::of(&LoggedConnection { signer: signer.cloned(), ..line.clone() }, rules)
        };
        let host = self.latest.host.as_ref();
        Contact {
            ownership: Ownership::of(signer, host),
            role: host.and_then(Role::of),
            allowed: self.allowed,
            blocked: self.blocked,
            sent: self.sent,
            received: self.received,
            first: self.first,
            latest: self.latest.start,
            block: self.block.as_ref().map(explain),
            is_blocked: false,
            app,
            signatures: self.signatures.clone(),
            to,
        }
    }
}

impl Contact {
    /// What Doorman has just let through or blocked.
    pub(crate) fn of_line(line: &LoggedConnection, rules: &Rules) -> Self {
        let contact = Tally::of(line.clone()).contact(line.program.bundle(), line.place(), rules);
        Self { is_blocked: line.action == Action::Block, ..contact }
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
