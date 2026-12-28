//! Conjured runes, ammunition and food answered from memory (channel memory save design 8.4).
//!
//! The caster and the ground are those of every cast from memory. The reagent comes from the copy
//! of what the Character carries, and what is made goes into it. All of it is one entry of the
//! list, recorded after the last check of the cast and before its effect under the same guards:
//! the player sees either the paid cast with its items or nothing of both.
//!
//! A worn reagent, a full backpack (conjured food then falls on the ground), and an item that
//! decays from the moment it is made stay with [`ComposedFreshAdmission::cast_world_items`] and
//! its transaction, as every cast does while the list of the Channel is off.
use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn grant_from_memory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        self.combat()
            .grant_from_memory(actor, session, command_id, intent)
            .await
    }
}
