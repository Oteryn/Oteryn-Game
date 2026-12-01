//! Exact creature facts for health-gated encounter waves.
use super::*;

impl ChannelRuntimeV1 {
    pub fn encounter_health_and_hits(
        &self,
        actor: ExactActorRef,
    ) -> Result<(i64, i64, u64), CarrierError> {
        let index = self.encounter_actor_index(actor)?;
        match self.encounter_slot(index) {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } => Ok((
                *health,
                spell_combat.maximum_health,
                spell_combat.encounter_hits,
            )),
            _ => Err(CarrierError::NotCreature),
        }
    }

    pub fn lock_encounter_ward(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let (health, _, _) = self.encounter_health_and_hits(actor)?;
        self.set_encounter_health_floor(actor, health)?;
        let index = self.encounter_actor_index(actor)?;
        if let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] {
            spell_combat.native_callback_move_locked = true;
        }
        Ok(())
    }

    pub fn track_encounter_hits_near(
        &mut self,
        actor: ExactActorRef,
        center: MovementLocalPosition,
        radius: u8,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        self.assert_encounter_slot_unreserved(index)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if *health > 0 => {
                spell_combat.encounter_hit_range = Some((center, radius));
                Ok(())
            }
            _ => Err(CarrierError::NotCreature),
        }
    }

    /// A threshold is a floor, so healing during a wave still allows damage
    /// back down to the same threshold.
    pub fn set_encounter_health_floor(
        &mut self,
        actor: ExactActorRef,
        floor: i64,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        self.assert_encounter_slot_unreserved(index)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if (0..=*health).contains(&floor) && *health > 0 => {
                spell_combat.encounter_damage_rule = (floor > 0).then_some(
                    super::encounter_damage::EncounterDamageRule::HealthFloor(floor),
                );
                Ok(())
            }
            _ => Err(CarrierError::PlanConflict),
        }
    }
}
