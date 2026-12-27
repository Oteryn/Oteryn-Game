//! Physical combat rules for the first Phosphorus incarnation while its hall is active.
use super::runtime_actor_spell::ActorCombatState;
use super::*;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/creatures/phosphorus-forms.json"),
    failure_limit: u8,
    initial: Key,
    final_form: Key,
);

pub const PHOSPHORUS_FINAL: &str = PROFILE.final_form;
const PHOSPHORUS: &[u8] = PROFILE.initial.as_bytes();
const FAILURE_LIMIT: u8 = PROFILE.failure_limit;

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

    /// Scale an exact hall or rematch actor at its committed arrival.
    pub fn apply_phosphorus_difficulty(
        &mut self,
        actor: ExactActorRef,
        selected: Option<([u8; 16], u8)>,
    ) -> Result<(), CarrierError> {
        let Some((context, difficulty)) = selected else {
            return Ok(());
        };
        self.owner_fence()?;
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
        if !(1..=28).contains(&difficulty)
            || context == [0; 16]
            || spell_combat.phosphorus_difficulty.is_some()
            || *health <= 0
            || *health != spell_combat.maximum_health
        {
            return Err(CarrierError::PlanConflict);
        }
        // Make Believe Quest, Modificadores por Dificuldade, levels 1–4.
        let maximum = health
            .checked_mul(100 + i64::from(difficulty) * 5)
            .ok_or(CarrierError::InvalidCreatureHealth)?
            / 100;
        spell_combat.phosphorus_difficulty = selected;
        spell_combat.maximum_health = maximum;
        *health = maximum;
        Ok(())
    }

    pub(super) fn phosphorus_attack_percent(&self, actor: ExactActorRef) -> u16 {
        let (difficulty, failures) = self
            .carrier
            .validate_ref(&self.continuity, actor.0)
            .ok()
            .and_then(|index| match &self.carrier.slots[index] {
                Slot::CreatureOccupied { spell_combat, .. } => Some((
                    spell_combat
                        .phosphorus_difficulty
                        .map_or(0, |(_, level)| level),
                    spell_combat.phosphorus_hall.map_or(0, |hall| hall.failures),
                )),
                _ => None,
            })
            .unwrap_or_default();
        100 + (u16::from(difficulty) + u16::from(failures)) * 10
    }

    /// The loot owner reads this level from the exact dead final form before cleanup.
    pub fn phosphorus_final_difficulty(&self, actor: ExactActorRef) -> Option<([u8; 16], u8)> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0).ok()?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            target_identity,
            ..
        } = &self.carrier.slots[index]
        else {
            return None;
        };
        if *health != 0 || target_identity.as_ref() != PHOSPHORUS_FINAL.as_bytes() {
            return None;
        }
        spell_combat.phosphorus_difficulty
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
