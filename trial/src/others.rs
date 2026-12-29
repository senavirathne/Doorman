//! Others have rules too: Windows' own firewall, the kill switch of a VPN, or another firewall. Each connection through
//! Doorman's adapter has to get the answer that it would get without Doorman. So Doorman copies their rules. What they ask
//! about the adapter, it answers itself, for the one that would be used without Doorman.
//!
//! Each of them has groups of rules. In a group, the first rule that holds decides, and a connection needs every group. In
//! Doorman's own group, it is one list for all of them.

use std::collections::{BTreeSet, HashMap};

/// Rules only grow to this size. Microsoft says nothing about a limit, and a blocklist can have many thousands of addresses.
const MOST_CONDITIONS: usize = 1000;

/// An adapter over which connections leave without Doorman.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub luid: u64,
    pub index: u32,
    /// Such as 6 for a cable and 71 for Wi-Fi.
    pub kind: u32,
    pub tunnel: u32,
    /// What Windows' firewall takes the network for: 1 is public, 2 is private, and 3 is the one of a company.
    pub profile: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Luid,
    Index,
    Kind,
    Tunnel,
    Profile,
}

/// What a rule asks about the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    /// One right answer is enough for all questions about the same field.
    pub field: u128,
    pub property: Property,
    pub expected: u64,
    /// Whether anything else is right.
    pub is_negated: bool,
}

/// Whether a rule counts for connections through Doorman. If they leave over several adapters, or if Doorman doesn't know a
/// question (None), the strict answer counts: a rule that blocks does, and one that permits doesn't.
pub fn counts(blocks: bool, questions: &[Option<Question>], exits: &[Exit]) -> bool {
    let holds = |exit: &Exit| {
        questions.iter().all(|question| match question {
            None => blocks,
            Some(Question { field, .. }) => {
                let mut same = questions.iter().flatten().filter(|other| other.field == *field);
                same.any(|question| question.is_right_for(exit))
            }
        })
    };
    if blocks { exits.is_empty() || exits.iter().any(holds) } else { !exits.is_empty() && exits.iter().all(holds) }
}

impl Question {
    fn is_right_for(&self, exit: &Exit) -> bool {
        let value = match self.property {
            Property::Luid => exit.luid,
            Property::Index => exit.index.into(),
            Property::Kind => exit.kind.into(),
            Property::Tunnel => exit.tunnel.into(),
            Property::Profile => exit.profile.into(),
        };
        (value == self.expected) != self.is_negated
    }
}

/// It holds if one of its conditions holds for each field that they are about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rule<T> {
    pub name: String,
    /// Else it permits.
    pub blocks: bool,
    pub conditions: Vec<Condition<T>>,
}

/// Such as “the port is 80”.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Condition<T> {
    pub field: u128,
    pub values: Values,
    /// The way that Windows has it. If that is a range, then `values` can be a part of it.
    pub original: T,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Values {
    /// Numbers, from the first to the last one, such as ports and addresses.
    Range(u128, u128),
    /// Only this one, such as an app.
    One(Vec<u8>),
    /// Such as a list of users. Two of them can have some in common.
    Unclear(Vec<u8>),
}

#[derive(Debug)]
pub struct Combined<T> {
    /// What these rules block is blocked, whatever the others say. Their order doesn't matter.
    pub always_blocked: Vec<Rule<T>>,
    /// For all the rest, the first one that holds decides. The last one permits everything.
    pub rules: Vec<Rule<T>>,
    /// Else it lacks something that a group blocks.
    pub is_exact: bool,
}

/// Blocks whatever one of the groups blocks.
pub fn combine<T: Clone>(groups: Vec<Vec<Rule<T>>>) -> Combined<T> {
    let mut combined = Combined { always_blocked: Vec::new(), rules: Vec::new(), is_exact: true };
    let shorter = |group: Vec<Rule<T>>| group.chunk_by(|one, next| one.blocks == next.blocks).flat_map(join).collect();
    combined.add(&[], groups.into_iter().map(shorter).collect());
    combined
}

/// Rules that only differ in one field, such as the app, become one. Windows needs seconds to change thousands of them. All of
/// these have to block, or all have to permit, so that their order doesn't matter.
fn join<T: Clone>(rules: &[Rule<T>]) -> Vec<Rule<T>> {
    let fields: BTreeSet<u128> = rules.iter().flat_map(|rule| &rule.conditions).map(|it| it.field).collect();
    let mut rules = rules.to_vec();
    for field in fields {
        let mut joined: Vec<Rule<T>> = Vec::new();
        let mut places: HashMap<Vec<Condition<()>>, usize> = HashMap::new();
        for rule in rules {
            let (about, others): (Vec<_>, Vec<_>) =
                rule.outline().conditions.into_iter().partition(|it| it.field == field);
            let is_clear = !about.is_empty() && !about.iter().any(|it| matches!(it.values, Values::Unclear(_)));
            let has_room = |&place: &usize| joined[place].conditions.len() + about.len() <= MOST_CONDITIONS;
            match places.get(&others).copied().filter(has_room) {
                Some(place) if is_clear => joined[place].add(rule, field),
                _ => {
                    if is_clear {
                        places.insert(others, joined.len());
                    }
                    joined.push(rule);
                }
            }
        }
        rules = joined;
    }
    rules
}

impl<T: Clone> Combined<T> {
    /// All that these groups say about the connections for which some conditions hold.
    fn add(&mut self, conditions: &[Condition<T>], groups: Vec<Vec<Rule<T>>>) {
        let mut groups: Vec<_> = groups.into_iter().map(|group| self.add_blocks_without_exception(group)).collect();
        groups.retain(|group| !group.is_empty());
        if groups.is_empty() {
            self.rules.push(Rule { name: String::new(), blocks: false, conditions: conditions.to_vec() });
            return;
        }
        let first = groups.remove(clearest(&groups));
        for rule in first {
            if rule.blocks {
                self.rules.push(rule);
            } else {
                // What this group permits, the others can still block.
                let others = groups.iter().map(|group| self.only_for(&rule.conditions, group)).collect();
                self.add(&rule.conditions, others);
            }
        }
        self.add(conditions, groups);
    }

    /// Returns the rest of the group, without the rules that never decide anything.
    fn add_blocks_without_exception(&mut self, mut group: Vec<Rule<T>>) -> Vec<Rule<T>> {
        if let Some(last) = group.iter().position(|rule| rule.conditions.is_empty()) {
            group.truncate(last + 1);
        }
        let mut rest: Vec<Rule<T>> = Vec::new();
        for rule in group {
            if rule.blocks && !rest.iter().any(|before| !before.blocks && before.shares_connections_with(&rule)) {
                self.always_blocked.push(rule);
            } else {
                rest.push(rule);
            }
        }
        while rest.last().is_some_and(|rule| !rule.blocks) {
            rest.pop();
        }
        rest
    }

    /// These rules, as far as they are about connections for which the conditions hold.
    fn only_for(&mut self, conditions: &[Condition<T>], rules: &[Rule<T>]) -> Vec<Rule<T>> {
        let mut result = Vec::new();
        for rule in rules {
            match both(conditions, &rule.conditions) {
                Both::Never => (),
                Both::If(conditions) => result.push(Rule { conditions, ..rule.clone() }),
                // Without an exception, the rest only gets stricter.
                Both::Unclear => self.is_exact &= !rule.blocks,
            }
        }
        result
    }
}

/// The group that goes first: the one whose exceptions leave no doubt about what the others block.
fn clearest<T: Clone>(groups: &[Vec<Rule<T>>]) -> usize {
    let is_clear = |first: &usize| {
        let exceptions = groups[*first].iter().filter(|rule| !rule.blocks);
        let others = groups.iter().enumerate().filter(|(at, _)| at != first).flat_map(|(_, group)| group);
        let blocks: Vec<_> = others.filter(|rule| rule.blocks).collect();
        exceptions.into_iter().all(|exception| {
            blocks.iter().all(|block| !matches!(both(&exception.conditions, &block.conditions), Both::Unclear))
        })
    };
    (0..groups.len()).find(is_clear).unwrap_or(0)
}

impl<T: Clone> Rule<T> {
    /// The other one only differs in this field. Windows needs all conditions about the same field next to each other.
    fn add(&mut self, other: Self, field: u128) {
        const AND_OTHERS: &str = " and others";
        if self.name != other.name && !self.name.ends_with(AND_OTHERS) {
            self.name.push_str(AND_OTHERS);
        }
        let end = self.conditions.iter().rposition(|it| it.field == field).map_or(0, |last| last + 1);
        let is_new = |it: &Condition<T>| {
            !self.conditions.iter().any(|known| (known.field, &known.values) == (it.field, &it.values))
        };
        let new: Vec<_> = other.conditions.into_iter().filter(|it| it.field == field && is_new(it)).collect();
        self.conditions.splice(end..end, new);
    }

    /// To compare it with another one.
    pub fn outline(&self) -> Rule<()> {
        let conditions =
            self.conditions.iter().map(|it| Condition { field: it.field, values: it.values.clone(), original: () });
        Rule { name: self.name.clone(), blocks: self.blocks, conditions: conditions.collect() }
    }

    fn shares_connections_with(&self, other: &Self) -> bool {
        !matches!(both(&self.conditions, &other.conditions), Both::Never)
    }
}

/// When the conditions of two rules hold at the same time.
enum Both<T> {
    Never,
    If(Vec<Condition<T>>),
    Unclear,
}

fn both<T: Clone>(one: &[Condition<T>], other: &[Condition<T>]) -> Both<T> {
    let about = |conditions: &[Condition<T>], field: u128| -> Vec<Condition<T>> {
        conditions.iter().filter(|condition| condition.field == field).cloned().collect()
    };
    let mut fields: Vec<u128> = one.iter().chain(other).map(|condition| condition.field).collect();
    fields.sort();
    fields.dedup();
    let (mut conditions, mut is_unclear) = (Vec::new(), false);
    for field in fields {
        match in_common(about(one, field), about(other, field)) {
            Both::Never => return Both::Never,
            Both::If(common) => conditions.extend(common),
            Both::Unclear => is_unclear = true,
        }
    }
    if is_unclear { Both::Unclear } else { Both::If(conditions) }
}

/// The same for the conditions about one field.
fn in_common<T: Clone>(one: Vec<Condition<T>>, other: Vec<Condition<T>>) -> Both<T> {
    let is_same = one.iter().map(|it| &it.values).eq(other.iter().map(|it| &it.values));
    if is_same || other.is_empty() {
        return Both::If(one);
    } else if one.is_empty() {
        return Both::If(other);
    }
    let (mut conditions, mut is_unclear) = (Vec::new(), false);
    for first in &one {
        for second in &other {
            match first.values.in_common(&second.values) {
                Common::Nothing => (),
                Common::Is(values) => conditions.push(Condition { values, ..first.clone() }),
                Common::Unclear => is_unclear = true,
            }
        }
    }
    if is_unclear {
        Both::Unclear
    } else if conditions.is_empty() {
        Both::Never
    } else {
        Both::If(conditions)
    }
}

enum Common {
    Nothing,
    Is(Values),
    Unclear,
}

impl Values {
    fn in_common(&self, other: &Self) -> Common {
        match (self, other) {
            (one, other) if one == other => Common::Is(one.clone()),
            (Self::One(_), Self::One(_)) => Common::Nothing,
            (Self::Range(from, to), Self::Range(other_from, other_to)) => {
                let (from, to) = (*from.max(other_from), *to.min(other_to));
                if from <= to { Common::Is(Self::Range(from, to)) } else { Common::Nothing }
            }
            _ => Common::Unclear,
        }
    }
}
