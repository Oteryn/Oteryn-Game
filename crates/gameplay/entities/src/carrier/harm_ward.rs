//! A live creature that only the named Characters can hurt.
use super::soul_war_health::{HealthSourceContext, HealthSourceKind};
use super::*;

/// The Characters whose hits count now. Every other player hits for nothing, and so does every
/// creature. Damage without an attacker, such as a field, is not held back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HarmWard(Arc<[CharacterId]>);

impl HarmWard {
    pub(super) fn stops(
        &self,
        attacker: Option<AttackerCommand>,
        source: Option<&HealthSourceContext>,
    ) -> bool {
        match attacker {
            Some(attacker) => !self.0.contains(&attacker.character),
            None => source.is_some_and(|source| matches!(source.kind, HealthSourceKind::NonPlayer)),
        }
    }
}

impl ChannelRuntimeV1 {
    /// Raises the ward or replaces the Characters that pass it.
    pub fn set_harm_ward(
        &mut self,
        actor: ExactActorRef,
        passing: &[CharacterId],
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if *health > 0 => {
                spell_combat.harm_ward = Some(HarmWard(passing.into()));
                Ok(())
            }
            _ => Err(CarrierError::CreatureTargetMismatch),
        }
    }

    /// Whether the ward of this creature lets the Character through now.
    #[must_use]
    pub fn passes_harm_ward(&self, actor: ExactActorRef, character: CharacterId) -> bool {
        let Ok(index) = self.encounter_actor_index(actor) else {
            return false;
        };
        match self.encounter_slot(index) {
            Slot::CreatureOccupied { spell_combat, .. } => spell_combat
                .harm_ward
                .as_ref()
                .is_none_or(|ward| ward.0.contains(&character)),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "harm_ward_tests.rs"]
mod tests;
