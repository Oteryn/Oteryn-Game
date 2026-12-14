//! The native Energy Cannon presents its current stored charge as a health bar.
use super::*;

impl ChannelRuntimeV1 {
    pub fn absorb_mimar_soul(
        &mut self,
        boss: ExactActorRef,
        soul: ExactActorRef,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if !self.matches_live_creature_identity(boss, b"oteryn:creature.mimar_haffar")
            || !self.matches_live_creature_identity(soul, b"oteryn:creature.trapped_soul")
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let boss_at = self.read_actor_position(boss)?.position();
        let soul_at = self.read_actor_position(soul)?.position();
        if boss_at.floor != 15
            || soul_at.floor != 15
            || boss_at.x.abs_diff(soul_at.x) > 1
            || boss_at.y.abs_diff(soul_at.y) > 1
        {
            return Err(CarrierError::InvalidCreatureTarget);
        }
        let index = self.carrier.validate_ref(&self.continuity, boss.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        self.remove_encounter_actor(soul)?;
        let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        spell_combat.mimar_soul_charges = spell_combat.mimar_soul_charges.saturating_add(1).min(5);
        Ok(())
    }

    pub(super) fn mimar_attack_percent(&self, boss: ExactActorRef) -> u16 {
        let charges = self
            .carrier
            .validate_ref(&self.continuity, boss.0)
            .ok()
            .and_then(|index| match &self.carrier.slots[index] {
                Slot::CreatureOccupied { spell_combat, .. } => {
                    Some(spell_combat.mimar_soul_charges)
                }
                _ => None,
            })
            .unwrap_or_default();
        100 + u16::from(charges) * 10
    }

    pub fn set_mimar_cannon_charge(
        &mut self,
        actor: ExactActorRef,
        charge: u16,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        // The quest encounter admits each stationary cannon directly at its source
        // cell. That admission does not create a recurring map-spawn binding.
        let position = self.read_actor_position(actor)?.position();
        let known_cannon = [
            (33864, b"oteryn:creature.energy_cannon".as_slice()),
            (33878, b"oteryn:creature.energy_cannon_right".as_slice()),
        ]
        .into_iter()
        .any(|(x, key)| {
            position
                == (MovementLocalPosition {
                    x,
                    y: 32689,
                    floor: 15,
                })
                && self.matches_live_creature_identity(actor, key)
        });
        if !known_cannon || charge > 100 {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        if spell_combat.maximum_health != 100 {
            return Err(CarrierError::PlanConflict);
        }
        // A zero charge is represented by one health in the original profile.
        *health = i64::from(charge.max(1));
        Ok(())
    }
}
