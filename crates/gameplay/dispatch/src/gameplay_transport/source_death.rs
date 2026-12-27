//! Copied source death handlers run through the canonical FIFO cursor.
//! Invoke exactly one deferred task after the existing timer owner arbiter
//! selects it using the notice's actual committed enqueue owner clock.

use super::actor_spell;
use super::attack;
use super::monster_profile_cycle::native_callbacks::NativeCallbacksSettlement as _;
use super::soul_war_callbacks::megalomania::phases::CopiedDeath as MegalomaniaDeath;
use super::soul_war_callbacks::megalomania::phases::CopiedDeathSettlement as _;
use super::*;
use crate::movement::monster_map::CurrentMonsterMap;

mod creature_step;
pub(super) mod death_scripts;
mod heart;
mod prepare_reward;
mod rotten;
mod soul_war;
mod uncredited;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use death_scripts::DeathScripts;
pub(super) use soul_war::SoulWarAction;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::PreparedSourceDeathAction;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::{KillDrainError};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::SourceDeathHold;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::{finish_without_corpse, next_owned_death_event, source_death_held};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::source_death_pending;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::{KillOutcome};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::{SourceWorkFamily, next_source_work, source_work_cutoff};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn source_profile_pass_can_resume(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        self.monsters()
            .source_profile_pass_can_resume(runtime, states, native, now)
    }

    pub(super) async fn drain_detached_malice_before_source_death(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        self.monsters()
            .drain_detached_malice_before_source_death(permit, now)
            .await
    }

    /// The Megalomania handler reads the live map of the dispatch.
    pub(super) async fn execute_megalomania_death(
        &self,
        megalomania: &MegalomaniaDeath,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), KillDrainError> {
        megalomania.execute(self, permit, action).await
    }

    /// The native callback owner settles the actions that no copied handler took.
    pub(super) async fn finish_native_death_action(
        &self,
        callbacks: &oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::NativeCallbacks,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), KillDrainError> {
        callbacks
            .finish_source_death_action(self, permit, action)
            .await
    }

    /// Execute a retained copied action after the read Map transaction and all
    /// volatile guards have ended. Unknown outcomes keep the exact payload.
    pub(super) async fn finish_prepared_source_death_action(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), KillDrainError> {
        let (action, callbacks) = {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                source_death_pending("prepare", "state_busy");
                return Err(KillDrainError::local(()));
            };
            let Some(action) = states.source_death_action.as_ref() else {
                return Ok(());
            };
            if !states.source_death_action_ready
                || !action.current_for(&runtime)
                || states
                    .source_death_action_reservation
                    .as_ref()
                    .is_none_or(|reservation| {
                        runtime
                            .validate_source_death_action_reservation(reservation)
                            .is_err()
                    })
            {
                source_death_pending("prepare", "not_ready_or_current");
                return Err(KillDrainError::local(()));
            }
            (action.clone(), states.native_callbacks.clone())
        };
        if let Some(reward) = &action.prepare_reward {
            prepare_reward::execute(reward, self, &action).await?;
        } else if let Some(heart) = &action.heart {
            heart::execute(heart, self, &action).await?;
        } else if let Some(soul_war) = &action.soul_war {
            soul_war::execute(soul_war, self, permit).await?;
        } else if let Some(megalomania) = &action.megalomania {
            self.execute_megalomania_death(megalomania, permit, &action)
                .await?;
        } else if let Some(rotten) = &action.rotten {
            rotten::execute(rotten, self, &action).await?;
        } else {
            self.finish_native_death_action(&callbacks, permit, &action)
                .await?;
        }
        let mut runtime = self.runtime.lock().await;
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            source_death_pending("ack_lock", "state_busy");
            return Err(KillDrainError::local(()));
        };
        if states.source_death_action.as_ref() != Some(&action) || !action.current_for(&runtime) {
            source_death_pending("ack_current", "mismatch");
            return Err(KillDrainError::local(()));
        }
        let Some(reservation) = states.source_death_action_reservation.as_ref().cloned() else {
            source_death_pending("ack_reservation", "absent");
            return Err(KillDrainError::local(()));
        };
        if runtime
            .validate_source_death_action_reservation(&reservation)
            .is_err()
        {
            source_death_pending("ack_reservation", "mismatch");
            return Err(KillDrainError::local(()));
        }
        let publication_refused = if action.prepare_reward.is_some() {
            false
        } else if let Some(heart) = &action.heart {
            heart::publish_vortex(heart, self).is_err()
        } else if let Some(soul_war) = &action.soul_war {
            !soul_war.current_for(&runtime)
        } else if let Some(megalomania) = &action.megalomania {
            !megalomania.completed(&states, &runtime, &action)
        } else if let Some(rotten) = &action.rotten {
            rotten.publish(&runtime, &mut states).is_err()
        } else {
            !matches!(
                callbacks.publish_source_death_action(&mut runtime, &action),
                Ok(true)
            )
        };
        if publication_refused {
            source_death_pending("ack_publish", "refused");
            return Err(KillDrainError::local(()));
        }
        if runtime
            .release_source_death_action_reservation(reservation)
            .is_err()
        {
            source_death_pending("ack_release", "refused");
            return Err(KillDrainError::local(()));
        }
        states.source_death_action_reservation = None;
        states.source_death_action_ready = false;
        if runtime
            .acknowledge_source_creature_death_event(action.begin(), action.event())
            .is_err()
        {
            source_death_pending("ack_cursor", "refused");
            return Err(KillDrainError::local(()));
        }
        states.source_death_action = None;
        states.source_death_action_ready = false;
        drop(states);
        drop(runtime);
        if let Some(heart) = &action.heart {
            heart::refresh_after_release(heart, self).await;
        } else if let Some(soul_war) = &action.soul_war {
            soul_war::refresh_after_release(soul_war, self).await;
        }
        Ok(())
    }

    pub(super) fn source_death_can_begin_without_timer_read(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
        now: u64,
    ) -> Result<bool, ()> {
        self.monsters()
            .source_death_can_begin_without_timer_read(runtime, states, now)
    }

    pub(super) fn prepare_source_death_head(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
        attack: &mut attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        self.monsters()
            .prepare_source_death_head(runtime, states, attack, room, native, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn drive_one_source_creature_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
        attack: &mut attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        parties: &super::monster_profile_cycle::physical_spell::ReferenceParties,
        now: u64,
        native_health_names: &crate::gameplay_transport::source_names::NativeHealthNamesData,
    ) -> Result<bool, KillDrainError> {
        self.monsters()
            .drive_one_source_creature_death(
                runtime,
                states,
                attack,
                room,
                native,
                map,
                parties,
                now,
                native_health_names,
            )
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
