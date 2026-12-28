//! The three loaded Rotten mechanics handlers share the canonical death cursor.

use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::PreparedSourceDeathAction;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::rotten::RottenDeathAction;

pub async fn execute(
    rotten: &RottenDeathAction,
    owner: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    action: &PreparedSourceDeathAction,
) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError> {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.try_lock().map_err(|_| ())?;
    let attack = owner.states.attack.try_lock().map_err(|_| ())?;
    if action.begin() != &rotten.begin
        || action.event() != &rotten.begin.events()[rotten.index]
        || !rotten.current_for(&runtime)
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
        return Err(
            oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(
                (),
            ),
        );
    }
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or(())?;
    if !native.qualifies_rotten_blood_callbacks(rotten.begin.content_digest()) {
        return Err(
            oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(
                (),
            ),
        );
    }
    if let Some(source) = &rotten.loot {
        let credited =
            attack
                .kills()
                .retain_bakragore_source_loot(&runtime, native, &rotten.begin, source)?;
        if !credited
            && attack
                .kills()
                .source_drop_refusal(&runtime, &rotten.begin)?
                .is_none()
        {
            if rotten.begin.has_reward_damage_credit()
                || rotten.begin.uncredited_corpse_item_key().is_none()
            {
                return Err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(()));
            }
            states.rotten_blood_callbacks.retain_bakragore_death_loot(
                &runtime,
                native,
                &rotten.begin,
                source,
            )?;
        }
    }
    // No await follows either publication. The existing death task keeps
    // the corpse closed until its same atomic ItemMINT owner reconciles it.
    Ok(())
}
