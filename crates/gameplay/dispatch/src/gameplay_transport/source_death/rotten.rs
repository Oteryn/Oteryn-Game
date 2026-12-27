//! The three loaded Rotten mechanics handlers share the canonical death cursor.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::rotten::RottenDeathAction;

/// The settlement of a Rotten Blood death, which reaches the admission.
pub(super) trait RottenDeathActionSettlement {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), super::KillDrainError>;
}

impl RottenDeathActionSettlement for RottenDeathAction {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), super::KillDrainError> {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.try_lock().map_err(|_| ())?;
        let attack = owner.states.attack.try_lock().map_err(|_| ())?;
        if action.begin() != &self.begin
            || action.event() != &self.begin.events()[self.index]
            || !self.current_for(&runtime)
            || states.source_death_action.as_ref() != Some(action)
            || !states.source_death_action_ready
            || states
                .source_death_action_reservation
                .as_ref()
                .is_none_or(|reservation| {
                    runtime
                        .validate_source_death_action_reservation(reservation)
                        .is_err()
                })
        {
            return Err(super::KillDrainError::local(()));
        }
        let native = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        if !native.qualifies_rotten_blood_callbacks(self.begin.content_digest()) {
            return Err(super::KillDrainError::local(()));
        }
        if let Some(source) = &self.loot {
            let credited = attack.kills().retain_bakragore_source_loot(
                &runtime,
                native,
                &self.begin,
                source,
            )?;
            if !credited
                && attack
                    .kills()
                    .source_drop_refusal(&runtime, &self.begin)?
                    .is_none()
            {
                if self.begin.has_reward_damage_credit()
                    || self.begin.uncredited_corpse_item_key().is_none()
                {
                    return Err(super::KillDrainError::local(()));
                }
                states.rotten_blood_callbacks.retain_bakragore_death_loot(
                    &runtime,
                    native,
                    &self.begin,
                    source,
                )?;
            }
        }
        // No await follows either publication. The existing death task keeps
        // the corpse closed until its same atomic ItemMINT owner reconciles it.
        Ok(())
    }
}
