//! Physical combat rules for the first Phosphorus incarnation while its hall is active.
use super::runtime_actor_spell::ActorCombatState;
use super::*;

const PHOSPHORUS: &[u8] = b"oteryn:creature.phosphorus";
const FAILURE_LIMIT: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct PhosphorusHall {
    exposed_until_ms: Option<u64>,
    failures: u8,
}

impl PhosphorusHall {
    pub(super) fn limit_damage(&self, health: i64, damage: i64, now_ms: Option<u64>) -> i64 {
        if now_ms
            .zip(self.exposed_until_ms)
            .is_some_and(|(now, until)| now < until)
        {
            // The creature retreats at one HP and cannot produce a death receipt.
            damage.min(health.saturating_sub(1).max(0))
        } else {
            0
        }
    }
}

impl ChannelRuntimeV1 {
    pub fn arm_phosphorus_hall(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let combat = self.phosphorus_combat(actor)?;
        if combat.phosphorus_hall.is_some() {
            return Err(CarrierError::PlanConflict);
        }
        combat.phosphorus_hall = Some(PhosphorusHall::default());
        Ok(())
    }

    pub fn expose_phosphorus_hall(
        &mut self,
        actor: ExactActorRef,
        until_ms: u64,
    ) -> Result<(), CarrierError> {
        let hall = self
            .phosphorus_combat(actor)?
            .phosphorus_hall
            .as_mut()
            .ok_or(CarrierError::PlanConflict)?;
        hall.exposed_until_ms = Some(until_ms);
        Ok(())
    }

    pub fn enrage_phosphorus_hall(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let hall = self
            .phosphorus_combat(actor)?
            .phosphorus_hall
            .as_mut()
            .ok_or(CarrierError::PlanConflict)?;
        hall.failures = hall.failures.saturating_add(1).min(FAILURE_LIMIT);
        Ok(())
    }

    pub(super) fn phosphorus_attack_percent(&self, actor: ExactActorRef) -> u16 {
        let stacks = self
            .carrier
            .validate_ref(&self.continuity, actor.0)
            .ok()
            .and_then(|index| match &self.carrier.slots[index] {
                Slot::CreatureOccupied { spell_combat, .. } => {
                    spell_combat.phosphorus_hall.map(|hall| hall.failures)
                }
                _ => None,
            })
            .unwrap_or_default();
        100 + u16::from(stacks) * 10
    }

    fn phosphorus_combat(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<&mut ActorCombatState, CarrierError> {
        self.owner_fence()?;
        if !self.matches_live_creature_identity(actor, PHOSPHORUS) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        Ok(spell_combat)
    }
}
