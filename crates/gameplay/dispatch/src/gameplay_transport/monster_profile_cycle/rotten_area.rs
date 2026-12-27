//! Literal Rotten minion onThink: one retained source cohort, canonical icons/KV.
use super::*;
use crate::ai_think::summon_plan::ReservedNativeThinkBatch;
use crate::content::QualifiedPublishedWorldContext;
use crate::durability::quest_state::rotten_area::{
    QualifiedRottenAreaSource, prepare_current_rotten_area_read,
};
use oteryn_gameplay_encounters::bosses::rotten_blood::area_icons;
use std::sync::Arc;

use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::{
    CohortProof, Pending,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    batch: &ReservedNativeThinkBatch,
    world: Option<&QualifiedPublishedWorldContext>,
    now: u64,
) -> Result<bool, ()> {
    if !native.qualifies_rotten_blood_callbacks(runtime.content_pin().server_artifact_digest()) {
        return Ok(false);
    }
    let Some(world) = world else { return Ok(false) };
    if !world.matches(room, runtime.content_pin()) {
        return Err(());
    }
    runtime.owner_fence().map_err(|_| ())?;
    if states.rotten_area.pending.is_none() {
        states
            .rotten_area
            .completed
            .retain(|(actor, _)| runtime.companion_snapshot(*actor).is_ok());
        for occurrence in batch.occurrences() {
            if states
                .rotten_area
                .completed
                .iter()
                .any(|(actor, seq)| *actor == occurrence.actor && *seq >= occurrence.sequence)
            {
                continue;
            }
            let Ok(snapshot) = runtime.companion_snapshot(occurrence.actor) else {
                continue;
            };
            if !runtime.contains_live_creature(occurrence.actor)
                || !area_icons::is_rotten_area_minion(&snapshot.state.policy.definition_key)
            {
                continue;
            }
            let source = QualifiedRottenAreaSource::from_reserved_current(
                runtime,
                native,
                room,
                world,
                *occurrence,
            )
            .ok_or(())?;
            let mut targets = Vec::new();
            for (actor, _, session) in runtime.positioned_actor_census().map_err(|_| ())? {
                let Some(session) = session else { continue };
                let event = super::super::SecureIdentifiers
                    .source_think_event_id()
                    .ok_or(())?;
                if let Some(target) = source.target(runtime, actor, session, event) {
                    targets.push(target)
                }
            }
            if targets
                .iter()
                .any(|target| states.has_pending_spell_commit(target.actor(), target.session()))
            {
                return Err(());
            }
            if targets.is_empty() {
                states
                    .rotten_area
                    .complete(occurrence.actor, occurrence.sequence);
                continue;
            }
            states
                .rotten_area
                .completed
                .try_reserve(1)
                .map_err(|_| ())?;
            let actors = targets
                .iter()
                .map(|target| (target.actor(), target.session()))
                .collect::<Vec<_>>();
            let read_plan = prepare_current_rotten_area_read(runtime, &actors).ok_or(())?;
            let proof = CohortProof::new(targets).ok_or(())?;
            let icon = Arc::new(
                runtime
                    .qualify_rotten_blood_icon_source(occurrence.actor, native)
                    .map_err(|_| ())?,
            );
            let cache = owner
                .activity_runtimes
                .rotten_area_cache((
                    *runtime.binding().world_id().as_bytes(),
                    native.source_digest(),
                    runtime.content_pin().activation_sequence(),
                ))
                .ok_or(())?;
            let (version, data) = {
                let mut shared = cache.lock().map_err(|_| ())?;
                if shared.busy.is_some() {
                    return Err(());
                }
                shared.version.checked_add(1).ok_or(())?;
                shared.busy = Some(proof.event);
                (shared.version, shared.data.clone())
            };
            let reservation =
                runtime
                    .prepare_source_actor_reservation(&proof)
                    .and_then(|mut value| {
                        runtime.reserve_source_actors(&mut value, &proof)?;
                        Ok(value)
                    });
            let reservation = match reservation {
                Ok(value) => value,
                Err(_) => {
                    let mut shared = cache.lock().map_err(|_| ())?;
                    if shared.busy == Some(proof.event) && shared.version == version {
                        shared.busy = None
                    }
                    return Err(());
                }
            };
            states.rotten_area.pending = Some(Pending {
                proof,
                reservation: Some(reservation),
                icon,
                cache,
                version,
                data,
                jobs: Vec::new(),
                effects: Vec::new(),
                job_cursor: 0,
                effect_cursor: 0,
                read: true,
                read_plan,
                scope: runtime.binding().runtime_scope(),
                generation: runtime.binding().scope_generation().get(),
                now_us: now,
            });
            break;
        }
    }
    #[cfg(test)]
    if let Some(pending) = states.rotten_area.pending.as_ref() {
        eprintln!(
            "ROTTEN_AREA_COHORT_RETAINED sequence={} targets={}",
            pending.proof.targets[0].occurrence().sequence,
            pending.proof.targets.len()
        );
    }
    Ok(states.rotten_area.pending())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn finish_rotten_area(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, crate::gameplay_transport::source_death::KillDrainError> {
        self.monsters().finish_rotten_area(permit).await
    }
}
