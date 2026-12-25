//! What pages find out about the log. The days before today don't change any more, so a page that looks again each second goes
//! through them only once.

use std::cell::RefCell;

use super::{Desktop, Pages};
use crate::{Days, LogSize, LoggedConnection};

/// A result for the days before today.
pub(super) struct Past<Question, Answer> {
    /// What the log had for these days. It can have less later, once Doorman has deleted something.
    size: LogSize,
    question: Question,
    answer: Answer,
}

/// Connections, one after the other.
pub(super) type Connections<'a> = Box<dyn Iterator<Item = LoggedConnection> + 'a>;

impl<D: Desktop> Pages<D> {
    /// Answers the question for the days before today and for today. None if the firewall is off.
    pub(super) fn past_and_today<Question: PartialEq, Answer: Clone + Default>(
        &self,
        known: &RefCell<Option<Past<Question, Answer>>>,
        days: Days,
        question: Question,
        answer: impl Fn(Connections) -> Answer,
    ) -> Option<[Answer; 2]> {
        let (today, mut size) = (self.desktop.now().day, self.desktop.log_size()?);
        let days = days.range(today);
        size.0.retain(|(day, _)| days.contains(day) && *day < today);
        // Taken out, because the app shows other pages while it goes through a long log.
        let same = known.take().filter(|past| past.size == size && past.question == question);
        let past = match (same, size.0.first(), size.0.last()) {
            (Some(past), ..) => past,
            (None, Some((first, _)), Some((last, _))) => {
                let answer = answer(self.desktop.connections(Days::Between(*first, *last))?);
                Past { size, question, answer }
            }
            _ => Past { size, question, answer: Answer::default() },
        };
        let earlier = past.answer.clone();
        known.replace(Some(past));
        let now =
            if days.contains(&today) { answer(self.desktop.connections(Days::Last(1))?) } else { Answer::default() };
        Some([earlier, now])
    }
}
