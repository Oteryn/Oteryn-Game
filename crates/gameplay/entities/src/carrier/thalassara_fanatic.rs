//! A cult guardian reaches its statue form through the physical combat owner.
use super::*;
use crate::CompanionSnapshot;

pub use oteryn_gameplay_content::content::bosses::activity_template::thalassara_fanatic::{
    ELITE_FANATIC, PETRIFIED_FANATIC,
};
use oteryn_gameplay_content::content::bosses::activity_template::thalassara_fanatic::{
    ELITE_HEALTH, STATUE_HEALTH,
};

/// The owner computes the cap after replay checks, retaining the original hit
/// in the damage receipt, including when the hit would otherwise be lethal.
pub(super) fn stop_at_petrification(health: i64, damage: i64) -> i64 {
    damage.min(health.saturating_sub(STATUE_HEALTH).max(0))
}

impl ChannelRuntimeV1 {
    pub fn arm_thalassara_fanatic(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let statue = self.companion_policy(PETRIFIED_FANATIC)?;
        if !self.matches_live_creature_identity(actor, ELITE_FANATIC.as_bytes())
            || self.live_creature_health(actor) != u64::try_from(ELITE_HEALTH).ok()
            || statue.maximum_health != STATUE_HEALTH
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        spell_combat.thalassara_fanatic_armed = true;
        Ok(())
    }

    pub fn petrify_thalassara_fanatic(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let snapshot = self.thalassara_fanatic_statue_change(actor, ELITE_FANATIC)?;
        if snapshot.health != STATUE_HEALTH {
            return Err(CarrierError::PlanConflict);
        }
        let prepared =
            self.prepare_creature_profile_transformation(&snapshot, PETRIFIED_FANATIC)?;
        self.commit_creature_profile_transformation(prepared)?;
        Ok(())
    }

    pub fn restore_thalassara_fanatic(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let snapshot = self.thalassara_fanatic_statue_change(actor, PETRIFIED_FANATIC)?;
        let prepared = self.prepare_creature_profile_transformation(&snapshot, ELITE_FANATIC)?;
        let backup = self.carrier.clone();
        let result = (|| {
            self.commit_creature_profile_transformation(prepared)?;
            let content = self.content_pin().server_artifact_digest();
            let max =
                u64::try_from(ELITE_HEALTH).map_err(|_| CarrierError::InvalidCreatureHealth)?;
            self.commit_source_creature_heal_batch(
                content,
                &[(actor, ELITE_FANATIC.to_owned(), max, max)],
            )?;
            Ok(())
        })();
        if result.is_err() {
            self.carrier = backup;
        }
        result
    }

    fn thalassara_fanatic_statue_change(
        &self,
        actor: ExactActorRef,
        definition: &str,
    ) -> Result<CompanionSnapshot, CarrierError> {
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        if !matches!(self.carrier.slots[index], Slot::CreatureOccupied { ref spell_combat, .. }
            if spell_combat.thalassara_fanatic_armed)
            || !self.matches_live_creature_identity(actor, definition.as_bytes())
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        self.companion_snapshot(actor)
    }
}
