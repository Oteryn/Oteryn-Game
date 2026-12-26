//! Registers the party spell feedback of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::actor_spell::{SpellCastIntent, SpellCastOutcome};
use crate::foundation::GameSessionId;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn party_spell_feedback(
        &self,
        session: GameSessionId,
        intent: &SpellCastIntent,
        outcome: &SpellCastOutcome,
    ) {
        self.social().party_spell_feedback(session, intent, outcome)
    }
}
