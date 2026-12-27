//! Source-qualified Primal Menace callbacks under the actual native creature turn.
//! Crystal 201189f the_primal_menace.lua:156-347 and hazard_primal.lua:60-80.
use super::actor_spell::ChannelSpellStates;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
#[cfg(test)]
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::{
    PrimalMenaceEffect, WaveKind,
};

mod deferred;
mod normal;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod retention_tests;
#[cfg(test)]
#[allow(unused_imports)]
use deferred::DeferredCallbacks;
pub(super) use normal::PendingNormalPrimal;

use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::PendingPodStep;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::PrimalCallbacks;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::{
    NORMAL_MAP_READ_GATE, normal_map_read_epoch_for_test,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::{
    PRIMAL_ROOM, emit_pod_damage_effects,
};

fn selected_primal_source_due(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    now: u64,
) -> Result<Option<u64>, ()> {
    if let Some(pending) = states.primal_callbacks.normal_pending() {
        if !pending.batch().current_for(runtime) {
            return Err(());
        }
        // This is the continuation of an actual reserved Think. Its existing
        // source preparation must finish before standalone callbacks can run.
        if !pending.source_ready() {
            return Ok(None);
        }
    }
    let Some(due) = states.primal_callbacks.next_source_due_time()? else {
        return Ok(None);
    };
    if due > now
        || super::source_death::source_work_cutoff(runtime, states)?
            .is_some_and(|cutoff| due > cutoff)
        || super::source_death::next_source_work(runtime, states, native)?
            != Some((super::source_death::SourceWorkFamily::Detached, due))
    {
        return Ok(None);
    }
    Ok(Some(due))
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    /// Run only an actual retained Primal deadline selected by the shared
    /// source arbiter. A fresh turn needs no synthetic native Think reservation.
    pub(in crate::gameplay_transport) async fn drain_selected_primal_source_work(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, DurabilityError> {
        let room = self
            .rooms()
            .gate_monster_ai()
            .ok_or(DurabilityError::Unavailable)?;
        if room.pinned_activity_source_room()
            != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        {
            return Ok(false);
        }
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(DurabilityError::Unavailable)?;
        let (due, step) = {
            let runtime = self.runtime.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| DurabilityError::Unavailable)?;
            if native.source_digest() != runtime.content_pin().server_artifact_digest()
                || room.compiled().server_digest() != native.source_digest()
                || !native.qualifies_primal_callbacks(native.source_digest())
            {
                return Err(DurabilityError::Unavailable);
            }
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            if states.source_death_action.is_some()
                || self
                    .states
                    .attack
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?
                    .kills()
                    .core_head()
                    .map_err(|()| DurabilityError::Unavailable)?
                    .is_some()
            {
                return Ok(false);
            }
            let Some(due) = selected_primal_source_due(&runtime, &states, native, now)
                .map_err(|()| DurabilityError::Unavailable)?
            else {
                return Ok(false);
            };
            let step = states
                .primal_callbacks
                .steps
                .iter()
                .find(|step| step.observed_us == due)
                .map(std::sync::Arc::clone);
            (due, step)
        };
        if let Some(step) = step {
            self.resolve_one_primal_pod_step(permit, &step, now, Some(due))
                .await?;
        } else {
            self.drain_primal_retained_through(permit, None, due, now)
                .await?;
        }
        Ok(true)
    }

    #[cfg(test)]
    pub(super) async fn drain_primal_pod_callbacks(&self) {
        self.quests().drain_primal_pod_callbacks().await;
    }
    pub(super) async fn drain_primal_pod_callback_unit(&self) {
        self.quests().drain_primal_pod_callback_unit().await;
    }
    #[cfg(test)]
    pub(super) async fn drain_primal_pod_creates_through(
        &self,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests().drain_primal_pod_creates_through(cutoff).await
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_primal_pod_expiries(&self) {
        self.quests().drain_primal_pod_expiries().await;
    }
}

pub(super) async fn step_in(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    committed: crate::foundation::MovementPositionSnapshot,
    now: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::step_in(
        &owner.quests(),
        permit,
        actor,
        session,
        committed,
        now,
    )
    .await;
}
impl super::ComposedFreshAdmission<'_, '_, '_> {
    /// The existing lane acquisition resolves this retained source before any
    /// subsequent Item writer. Unknown COMMIT keeps the exact pending actor and
    /// source step; it cannot publish a rejection or expose a successor session.
    pub(super) async fn resolve_primal_pod_steps(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        for _ in 0..5 {
            let pending = {
                self.states
                    .spell_states
                    .lock()
                    .await
                    .primal_callbacks
                    .steps
                    .first()
                    .map(std::sync::Arc::clone)
            };
            let Some(pending) = pending else {
                return Ok(());
            };
            self.resolve_one_primal_pod_step(permit, &pending, self.owner_now().get(), None)
                .await?;
        }
        Ok(())
    }

    async fn resolve_one_primal_pod_step(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        pending: &std::sync::Arc<PendingPodStep>,
        execution_now: u64,
        selected_due: Option<u64>,
    ) -> Result<(), DurabilityError> {
        let receipt = self
            .root
            .commit_primal_pod_step(permit, self.character, self.holder, &pending.source)
            .await
            .map_err(super::spell_item_durability_error)?;
        self.states.loop_ground.invalidate();
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(due) = selected_due {
            runtime
                .owner_fence()
                .map_err(|_| DurabilityError::Unavailable)?;
            let native = self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or(DurabilityError::Unavailable)?;
            if states.source_death_action.is_some()
                || self
                    .states
                    .attack
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?
                    .kills()
                    .core_head()
                    .map_err(|()| DurabilityError::Unavailable)?
                    .is_some()
                || selected_primal_source_due(&runtime, &states, native, execution_now)
                    .map_err(|()| DurabilityError::Unavailable)?
                    != Some(due)
            {
                return Err(DurabilityError::Unavailable);
            }
        }
        let Some(index) = states
            .primal_callbacks
            .steps
            .iter()
            .position(|step| std::sync::Arc::ptr_eq(step, pending))
        else {
            return Ok(());
        };
        // Removing the pending marker and installing the effect share the
        // same held physical owners; no heal, handoff or successor intervenes.
        states.primal_callbacks.steps.remove(index);
        let Some(receipt) = receipt else {
            return Ok(());
        };
        let step_unix_ms = receipt.step_unix_ms;
        let applied = pending
            .applied_events
            .load(std::sync::atomic::Ordering::Relaxed);
        for (event, timer) in std::iter::once(receipt.source_timer_unix_ms)
            .chain(receipt.additional_source_timers_unix_ms)
            .enumerate()
            .skip(applied)
        {
            use oteryn_gameplay_encounters::bosses::hazard_primal::primal_pod::{PodStep, step_in};
            if let PodStep::DamageAndRemove { life_drain } = step_in(
                timer,
                step_unix_ms,
                u64::from(pending.maximum_health),
                pending.hazard,
                true,
            ) {
                let Ok(damage) = u32::try_from(life_drain) else {
                    states
                        .primal_callbacks
                        .steps
                        .insert(index, std::sync::Arc::clone(pending));
                    return Err(DurabilityError::Unavailable);
                };
                let now =
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(execution_now);
                let hit = states.apply_creature_damage_kind(
                    &runtime,
                    pending.actor,
                    pending.session,
                    damage,
                    crate::player_lethal::PlayerHitKind::LifeDrain,
                    now,
                    oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
                );
                if hit.is_none() && !states.is_dead(pending.actor) {
                    states
                        .primal_callbacks
                        .steps
                        .insert(index, std::sync::Arc::clone(pending));
                    return Err(DurabilityError::Unavailable);
                }
                if let Some(room) = self.effective_rooms().gate_field_step_ingress()
                    && let Ok(at) = runtime.read_actor_position(pending.actor)
                {
                    emit_pod_damage_effects(room, at.position());
                }
                self.states.server_messages.send_current(
                    pending.session,
                    oteryn_protocol_oteryn::zones_nologout::ServerMessage::StatusText(
                        PRIMAL_ROOM.explode.into(),
                    ),
                );
            }
            pending
                .applied_events
                .store(event + 1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_primal_core_prefix(
        &self,
        target: ExactActorRef,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests().drain_primal_core_prefix(target, cutoff).await
    }
    pub(in crate::gameplay_transport) async fn drain_primal_core_prefix_with_permit(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        target: ExactActorRef,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests()
            .drain_primal_core_prefix_with_permit(permit, target, cutoff)
            .await
    }
    async fn drain_primal_retained_through(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        expected_head: Option<(
            ExactActorRef,
            crate::foundation::CreatureDeathOccurrenceKey,
            Option<oteryn_simulation_determinism::SemanticTimeMicros>,
        )>,
        cutoff: u64,
        now: u64,
    ) -> Result<bool, DurabilityError> {
        self.quests()
            .drain_primal_retained_through(permit, expected_head, cutoff, now)
            .await
    }
}
