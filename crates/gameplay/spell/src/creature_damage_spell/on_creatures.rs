//! What a spell of a player's creature does to another creature. The target facts, the hit and
//! its credit belong to the caller; only the branch and the amount of one cast are read here.
use super::*;

impl SpellSource {
    /// The branch this cast takes where it only deals damage or conditions. A windup, a chain,
    /// an appearance and a dispelled invisibility have owners that know players only, and a
    /// creature has no mana to lose (Crystal game.cpp `combatChangeMana`).
    #[must_use]
    pub fn on_creatures(&self, proposal: &ProfileAbilityProposal) -> Option<&Self> {
        let source = self
            .selected_variant(proposal)
            .ok()?
            .map_or(self, |(_, child)| child);
        let element = source.element.as_deref();
        (source.windup.is_none()
            && source.chain.is_none()
            && source.appearances.is_empty()
            && !source.dispel_invisible
            && !source.source_none_correction
            && element != Some("mana_drain")
            && (element.is_some() || !source.conditions.is_empty()))
        .then_some(source)
    }

    /// The damage of this cast, one draw for all it hits; the same draw a wild monster's makes.
    #[must_use]
    pub fn drawn_damage(&self, proposal: &ProfileAbilityProposal) -> Option<u32> {
        let draw = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(self.content_digest),
            cast_occurrence(proposal),
            "damage_draw",
            self.entry_index as u64,
        )
        .ok()?;
        u32::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
            draw,
            i64::from(self.minimum),
            i64::from(self.maximum),
        ))
        .ok()
    }
}
