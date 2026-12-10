use super::protocol::indexed_feedback_text;
use oteryn_session::{CastOutcome, SpellCastDisposition, SpellCastRefusalDetail};

/// The last cast's feedback line, shown until the next cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpellFeedback {
    last: Option<(SpellCastDisposition, Option<SpellCastRefusalDetail>)>,
}

impl SpellFeedback {
    pub const fn record(&mut self, disposition: SpellCastDisposition) {
        self.last = Some((disposition, None));
    }

    pub(crate) const fn record_outcome(&mut self, outcome: &CastOutcome) {
        self.last = Some((outcome.disposition, outcome.refusal_detail));
    }

    #[must_use]
    pub const fn text(&self) -> Option<&'static str> {
        match self.last {
            Some((disposition, detail)) => Some(indexed_feedback_text(disposition, detail)),
            None => None,
        }
    }
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;
