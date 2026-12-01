//! Exact-incarnation damage rules for encounter phases.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncounterDamageRule {
    Immune,
    HealthFloor(i64),
    /// Cancel the triggering hit and latch the transition for the phase owner.
    Threshold {
        percent: u8,
        reached: bool,
    },
    Reduction {
        percent: u8,
    },
}

impl EncounterDamageRule {
    pub(super) fn resolve(&mut self, health: i64, maximum: i64, damage: i64) -> i64 {
        match self {
            Self::Immune | Self::Threshold { reached: true, .. } => 0,
            Self::HealthFloor(floor) => damage.min(health.saturating_sub(*floor).max(0)),
            Self::Threshold { percent, reached } => {
                let threshold = i128::from(maximum) * i128::from(*percent) / 100;
                *reached = i128::from(health.saturating_sub(damage)) <= threshold;
                if *reached { 0 } else { damage }
            }
            Self::Reduction { percent } => {
                let factor = i64::from(100 - (*percent).min(100));
                damage / 100 * factor + damage % 100 * factor / 100
            }
        }
    }
}

/// Mutable damage rules are staged and published with the same HP successor.
#[derive(Debug)]
pub(super) struct EncounterDamage {
    pub(super) rule: Option<EncounterDamageRule>,
    pub(super) shields: Option<super::arbaziloth::ShieldSequence>,
    maximum: i64,
    minimum: i64,
}

impl EncounterDamage {
    pub(super) fn capture(combat: &super::runtime_actor_spell::ActorCombatState) -> Self {
        Self {
            rule: combat.encounter_damage_rule,
            shields: combat.arbaziloth_shields,
            maximum: combat.maximum_health,
            minimum: combat.encounter_damage_floor.unwrap_or_default().max(
                combat
                    .encounter_vulnerability_ms
                    .as_ref()
                    .map_or(0, |(_, minimum)| *minimum),
            ),
        }
    }

    pub(super) fn resolve(
        &mut self,
        health: i64,
        damage: i64,
        now_ms: Option<u64>,
    ) -> Result<i64, CarrierError> {
        let damage = match self.shields.as_mut() {
            Some(shield) => shield.limit_damage(health, self.maximum, damage, now_ms)?,
            None => damage,
        };
        let damage = self
            .rule
            .as_mut()
            .map_or(damage, |rule| rule.resolve(health, self.maximum, damage));
        Ok(if self.minimum > 0 {
            damage.min(health.saturating_sub(self.minimum).max(0))
        } else {
            damage
        })
    }
}

impl ChannelRuntimeV1 {
    pub fn set_encounter_damage_rule(
        &mut self,
        actor: ExactActorRef,
        rule: EncounterDamageRule,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if *health > 0 => {
                spell_combat.encounter_damage_rule = Some(rule);
                Ok(())
            }
            _ => Err(CarrierError::CreatureNotActionable),
        }
    }

    pub fn set_encounter_movement_locked(
        &mut self,
        actor: ExactActorRef,
        locked: bool,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if *health > 0 => {
                spell_combat.encounter_move_locked = locked;
                Ok(())
            }
            _ => Err(CarrierError::CreatureNotActionable),
        }
    }

    pub fn encounter_damage_rule(&self, actor: ExactActorRef) -> Option<EncounterDamageRule> {
        self.owner_fence().ok()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0).ok()?;
        match &self.carrier.slots[index] {
            Slot::CreatureOccupied { spell_combat, .. } => spell_combat.encounter_damage_rule,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EncounterDamageRule;

    #[test]
    fn encounter_damage_latches_threshold_and_cancels_overkill() {
        let mut rule = EncounterDamageRule::Threshold {
            percent: 50,
            reached: false,
        };
        assert_eq!(rule.resolve(101, 101, 50), 50);
        assert_eq!(rule.resolve(51, 101, i64::MAX), 0);
        assert_eq!(
            rule,
            EncounterDamageRule::Threshold {
                percent: 50,
                reached: true
            }
        );
        assert_eq!(rule.resolve(101, 101, 1), 0);
        assert_eq!(
            EncounterDamageRule::Reduction { percent: 95 }.resolve(100, 100, 101),
            5
        );
    }
}
