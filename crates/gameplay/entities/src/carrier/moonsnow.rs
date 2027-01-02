//! The first hit into red health revives the armed defender before death settlement.
use super::*;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/creatures/moonsnow-revival.json"),
    magnolia: Key,
    red_percent: i64,
    revived_health: i64,
    spawn: (i32,i32,i16),
);

pub const MAGNOLIA: &str = PROFILE.magnolia;
pub const REVIVED_HEALTH: i64 = PROFILE.revived_health;
const SPAWN: MovementLocalPosition = MovementLocalPosition {
    x: PROFILE.spawn.0,
    y: PROFILE.spawn.1,
    floor: PROFILE.spawn.2,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Revival {
    #[default]
    Unarmed,
    FirstLife,
    BurstOwed,
    LastLife,
}

impl Revival {
    pub(super) fn cancel_damage(
        self,
        damage: i64,
        health: i64,
        maximum: i64,
    ) -> Option<(Self, i64)> {
        match self {
            // Match the whole percentage projected to the creature bar, including overkill.
            Self::FirstLife
                if damage > 0
                    && maximum > 0
                    && i128::from(health.saturating_sub(damage)) * 100 / i128::from(maximum)
                        <= i128::from(PROFILE.red_percent) =>
            {
                Some((Self::BurstOwed, REVIVED_HEALTH))
            }
            Self::BurstOwed => Some((Self::BurstOwed, health)),
            _ => None,
        }
    }
}

impl ChannelRuntimeV1 {
    /// Called inside the staged source encounter after the native defender exists.
    pub fn arm_moonsnow_magnolia(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if !self
            .read_actor_position(actor)
            .is_ok_and(|position| position.position() == SPAWN)
            || !self.matches_live_creature_identity(actor, MAGNOLIA.as_bytes())
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        if spell_combat.moonsnow != Revival::Unarmed || spell_combat.maximum_health < REVIVED_HEALTH
        {
            return Err(CarrierError::PlanConflict);
        }
        spell_combat.moonsnow = Revival::FirstLife;
        Ok(())
    }

    pub fn moonsnow_first_life(&self, actor: ExactActorRef) -> bool {
        self.carrier.validate_ref(&self.continuity, actor.0).is_ok_and(|index| {
            matches!(&self.carrier.slots[index], Slot::CreatureOccupied { spell_combat, health, .. }
                if spell_combat.moonsnow == Revival::FirstLife && *health > 0)
        })
    }

    pub fn moonsnow_revival_due(&self, actor: ExactActorRef) -> bool {
        self.carrier.validate_ref(&self.continuity, actor.0).is_ok_and(|index| {
            matches!(&self.carrier.slots[index], Slot::CreatureOccupied { spell_combat, health, .. }
                if spell_combat.moonsnow == Revival::BurstOwed && *health > 0)
        })
    }

    /// Only the current source owner opens this life after committing the ice burst.
    pub fn finish_moonsnow_revival(&mut self, actor: ExactActorRef) {
        let Ok(index) = self.carrier.validate_ref(&self.continuity, actor.0) else {
            return;
        };
        if let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index]
            && spell_combat.moonsnow == Revival::BurstOwed
        {
            spell_combat.moonsnow = Revival::LastLife;
        }
    }
}
