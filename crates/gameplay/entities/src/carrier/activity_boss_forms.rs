//! A phased activity boss keeps its actor identity and contributor ledger across forms.
use super::*;
use oteryn_gameplay_content::content::bosses::activity_template::BossFormSequence;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ActivityBossForms {
    rules: Arc<BossFormSequence>,
    phase: usize,
    pending: Option<(u64, FormChange)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormChange {
    Advance,
    Revert,
}

impl ActivityBossForms {
    pub(super) fn new(rules: Arc<BossFormSequence>) -> Self {
        Self {
            rules,
            phase: 0,
            pending: None,
        }
    }

    pub(super) fn limit_damage(&mut self, health: i64, damage: i64, now_ms: u64) -> i64 {
        let Some(threshold) = self.rules.forms[self.phase].advance_at_health else {
            return damage;
        };
        if damage > 0
            && health.saturating_sub(damage) <= threshold
            && !matches!(self.pending, Some((_, FormChange::Advance)))
        {
            self.pending = Some((
                now_ms.saturating_add(self.rules.advance_delay_ms),
                FormChange::Advance,
            ));
        }
        damage.min(health.saturating_sub(1))
    }

    fn due_change(&self, now_ms: u64) -> Option<FormChange> {
        self.pending
            .filter(|(due, _)| *due <= now_ms)
            .map(|(_, change)| change)
    }

    fn finish_change(&mut self, change: FormChange, now_ms: u64) {
        self.pending = match change {
            FormChange::Advance => {
                self.phase += 1;
                Some((
                    now_ms.saturating_add(self.rules.revert_delay_ms),
                    FormChange::Revert,
                ))
            }
            FormChange::Revert => {
                self.phase -= 1;
                None
            }
        };
    }
}

impl ChannelRuntimeV1 {
    fn activity_boss_forms(&self, actor: ExactActorRef) -> Option<&ActivityBossForms> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0).ok()?;
        match &self.carrier.slots[index] {
            Slot::CreatureOccupied {
                spell_combat,
                health,
                ..
            } if *health > 0 => spell_combat.activity_boss_forms.as_ref(),
            _ => None,
        }
    }

    pub fn activity_boss_form_due_us(&self) -> Option<u64> {
        let forms = self.activity_boss_forms(self.activity_form_actor?)?;
        forms.pending.map(|(due, _)| due.saturating_mul(1_000))
    }

    pub fn activity_boss_ready(
        &self,
        snapshot: &super::runtime_actor_companion::CompanionSnapshot,
        defeat_creature: &str,
    ) -> bool {
        if self.activity_form_actor != Some(snapshot.actor) {
            return snapshot.state.policy.definition_key == defeat_creature;
        }
        snapshot.state.lifecycle_epoch == 0
            && snapshot.health == snapshot.maximum_health
            && self
                .activity_boss_forms(snapshot.actor)
                .is_some_and(|forms| {
                    forms.phase == 0
                        && forms.pending.is_none()
                        && forms
                            .rules
                            .forms
                            .last()
                            .is_some_and(|form| form.creature == defeat_creature)
                })
    }

    pub(super) fn bind_activity_boss_forms(
        &mut self,
        actor: ExactActorRef,
        sequence: Arc<BossFormSequence>,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        let [opening, _, ..] = sequence.forms.as_slice() else {
            return Err(CarrierError::InvalidSpawnDefinition);
        };
        if self.activity_form_actor.is_some()
            || !self.matches_live_creature_identity(actor, opening.creature.as_bytes())
        {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        let maximum = opening.maximum_health;
        *health = maximum;
        spell_combat.maximum_health = maximum;
        spell_combat.activity_boss_forms = Some(ActivityBossForms::new(sequence));
        self.activity_form_actor = Some(actor);
        Ok(())
    }

    pub fn tick_activity_boss_form(
        &mut self,
        now_us: u64,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        let Some(actor) = self.activity_form_actor else {
            return Ok(None);
        };
        let Some(forms) = self.activity_boss_forms(actor) else {
            self.activity_form_actor = None;
            return Ok(None);
        };
        let now_ms = now_us / 1_000;
        let Some(change) = forms.due_change(now_ms) else {
            return Ok(None);
        };
        let mut next = forms.clone();
        next.finish_change(change, now_ms);
        let before = self.companion_snapshot(actor)?;
        if before.state.policy.definition_key != forms.rules.forms[forms.phase].creature {
            return Err(CarrierError::PlanConflict);
        }
        let form = &next.rules.forms[next.phase];
        let prepared = self.prepare_full_health_profile_transformation(
            &before,
            &form.creature,
            form.maximum_health,
        )?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.commit_creature_profile_transformation(prepared)?;
        if let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index] {
            spell_combat.activity_boss_forms = Some(next);
        }
        Ok(Some(actor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_content::content::bosses::activity_template::BossForm;

    #[test]
    fn activity_boss_forms_cross_threshold_once_and_cancel_the_previous_revert() {
        let mut state = ActivityBossForms::new(Arc::new(BossFormSequence {
            advance_delay_ms: 50,
            revert_delay_ms: 60_000,
            forms: vec![
                BossForm {
                    creature: "creature:first".into(),
                    maximum_health: 100,
                    advance_at_health: Some(20),
                },
                BossForm {
                    creature: "creature:second".into(),
                    maximum_health: 100,
                    advance_at_health: Some(0),
                },
                BossForm {
                    creature: "creature:third".into(),
                    maximum_health: 100,
                    advance_at_health: None,
                },
            ],
        }));
        assert_eq!(state.limit_damage(100, 79, 100), 79);
        assert_eq!(state.pending, None);
        assert_eq!(state.limit_damage(21, 100, 101), 20);
        assert_eq!(state.limit_damage(1, 25, 120), 0);
        assert_eq!(state.due_change(150), None);
        assert_eq!(state.due_change(151), Some(FormChange::Advance));
        state.finish_change(FormChange::Advance, 151);
        assert_eq!(state.limit_damage(100, 100, 59_000), 99);
        assert_eq!(state.due_change(59_050), Some(FormChange::Advance));
        state.finish_change(FormChange::Advance, 59_050);
        assert_eq!(state.due_change(60_151), None);
        assert_eq!(state.limit_damage(100, 100, 61_000), 100);
        assert_eq!(state.due_change(119_050), Some(FormChange::Revert));
        state.finish_change(FormChange::Revert, 119_050);
        assert_eq!(state.phase, 1);
        assert_eq!(state.pending, None);
    }
}
