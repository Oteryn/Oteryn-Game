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
