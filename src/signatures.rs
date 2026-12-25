//! What several checks have found out about who has signed a program.

use crate::{Contact, Moment, Signer, Unverified};

/// The last answer of macOS, and the last check that it couldn't finish. A failed check says nothing about the program, so it
/// never takes the place of an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signatures {
    answer: Option<(Moment, Signer)>,
    failure: Option<(Moment, Signer)>,
}

impl Signatures {
    /// Of an app that has these contacts.
    pub(crate) fn of<'a>(contacts: impl IntoIterator<Item = &'a Contact>) -> Self {
        let mut all = Self::default();
        contacts.into_iter().for_each(|contact| all.extend(&contact.signatures));
        all
    }

    pub(crate) fn add(&mut self, moment: Moment, signer: &Signer) {
        let last = if signer.is_conclusive() { &mut self.answer } else { &mut self.failure };
        match last {
            Some((before, _)) if *before > moment => {}
            Some((before, same)) if same == signer => *before = moment,
            _ => *last = Some((moment, signer.clone())),
        }
    }

    pub(crate) fn extend(&mut self, others: &Self) {
        [&others.answer, &others.failure].into_iter().flatten().for_each(|(moment, signer)| self.add(*moment, signer));
    }

    /// Why nobody can confirm who has made the program. None if someone can, or if macOS hasn't given an answer.
    pub(crate) fn unverified(&self) -> Option<Unverified> {
        match self.answer {
            Some((_, Signer::Unverified(reason))) => Some(reason),
            _ => None,
        }
    }

    /// Why nobody knows it, if there was no answer yet.
    pub fn signer(&self) -> Option<&Signer> {
        self.answer.as_ref().or(self.failure.as_ref()).map(|(_, signer)| signer)
    }

    /// When macOS has given its last answer.
    pub fn answered(&self) -> Option<Moment> {
        self.answer.as_ref().map(|(moment, _)| *moment)
    }

    /// A check after that answer.
    pub fn newer_failure(&self) -> Option<&(Moment, Signer)> {
        self.failure.as_ref().filter(|(moment, _)| self.answered().is_some_and(|answered| *moment > answered))
    }
}
