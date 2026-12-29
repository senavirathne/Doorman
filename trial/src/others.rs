//! Others have filters too: Windows' own firewall, the kill switch of a VPN, or another firewall. Each connection through
//! Doorman's adapter has to get the answer that it would get without Doorman. So Doorman copies their filters. What they ask
//! about the adapter, it answers itself, for the one that would be used without Doorman.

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

/// What a filter asks about the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    pub property: Property,
    pub expected: u64,
    /// Whether anything else is right.
    pub is_negated: bool,
}

/// Whether a filter counts for connections through Doorman. If they leave over several adapters, or if Doorman doesn't know a
/// question (None), the strict answer counts: a filter that blocks does, and one that permits doesn't.
pub fn counts(blocks: bool, questions: &[Option<Question>], exits: &[Exit]) -> bool {
    let holds = |exit: &Exit| {
        questions.iter().all(|question| match question {
            None => blocks,
            Some(Question { property, .. }) => {
                let same = questions.iter().flatten().filter(|other| other.property == *property);
                same.into_iter().any(|question| question.is_right_for(exit))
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
