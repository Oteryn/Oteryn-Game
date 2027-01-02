//! Private continuation of the original Primal source/native owner turn.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::primal_callbacks::{NORMAL_MAP_READ_EPOCH, NORMAL_MAP_READ_GATE};
use crate::gameplay_transport::primal_callbacks::{draw, in_room};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::normal::PendingNormalPrimal;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think as primal;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::{
    PrimalMenaceEffect, PrimalMenaceThinkFacts, WaveKind,
};
use oteryn_simulation_determinism::GameplayDecisionRoot;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The lane stays held; every volatile native guard ends before SQL begins.
    pub async fn finish_primal_normal_source(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        let room = self
            .rooms()
            .gate_monster_ai()
            .ok_or(DurabilityError::Unavailable)?;
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(DurabilityError::Unavailable)?;
        let (pending, plan, scope, generation) = {
            let runtime = self.runtime.lock().await;
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_native_error| DurabilityError::Unavailable)?;
            let pending = states
                .primal_callbacks
                .normal_pending()
                .ok_or(DurabilityError::Unavailable)?;
            if !pending.batch().current_for(&runtime) {
                return Err(DurabilityError::Unavailable);
            }
            if pending.source_known() {
                drop(states);
                drop(runtime);
                return self.finish_primal_normal_deadlines(permit, &pending).await;
            }
            if self
                .states
                .attack
                .try_lock()
                .map_err(|_native_error| DurabilityError::Unavailable)?
                .kills()
                .core_head()
                .map_err(|()| DurabilityError::Unavailable)?
                .is_some()
            {
                return Err(DurabilityError::Unavailable);
            }
            if room.pinned_activity_source_room()
                != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
                || !matches!(
                    runtime.binding().runtime_scope(),
                    crate::foundation::RuntimeScopeRefV1::Instance { .. }
                )
                || room.compiled().server_digest() != native.source_digest()
                || native.source_digest() != runtime.content_pin().server_artifact_digest()
                || !native.qualifies_primal_callbacks(native.source_digest())
            {
                return Err(DurabilityError::Unavailable);
            }
            let owner = states
                .primal_callbacks
                .owner
                .try_lock()
                .map_err(|_native_error| DurabilityError::Unavailable)?;
            let census = runtime
                .positioned_actor_census()
                .map_err(|_native_error| DurabilityError::Unavailable)?;
            let boss = owner.boss.or_else(|| {
                census.iter().find_map(|(actor, position, session)| {
                    (session.is_none()
                        && in_room(position.position())
                        && runtime.matches_live_creature_identity(
                            *actor,
                            primal::PRIMAL_MENACE_KEY.as_bytes(),
                        ))
                    .then_some(*actor)
                })
            });
            let Some(boss) = boss else {
                pending.source_known.store(true, Ordering::Release);
                drop(owner);
                drop(states);
                drop(runtime);
                return self.finish_primal_normal_deadlines(permit, &pending).await;
            };
            if !pending
                .batch()
                .occurrences()
                .iter()
                .any(|occurrence| occurrence.actor == boss)
            {
                pending.source_known.store(true, Ordering::Release);
                drop(owner);
                drop(states);
                drop(runtime);
                return self.finish_primal_normal_deadlines(permit, &pending).await;
            }
            let Some(snapshot) = source_snapshot_or_skip(&runtime, boss, &pending)
                .map_err(|()| DurabilityError::Unavailable)?
            else {
                // Source onThink does not run for a dead/retired boss. Keep
                // the SAME reservation: live minions still own their thinks.
                pending.source_known.store(true, Ordering::Release);
                drop(owner);
                drop(states);
                drop(runtime);
                return self.finish_primal_normal_deadlines(permit, &pending).await;
            };
            let center = owner.think.centre().unwrap_or(snapshot.position);
            let mut positions = Vec::new();
            positions
                .try_reserve_exact(121)
                .map_err(|_native_error| DurabilityError::Unavailable)?;
            // Fresh getSpawnPosition reads exactly radius5. This phase only
            // records scheduled work; each later admission proves its own
            // SourceSpawnPlan candidates, including any fallback neighbours.
            for dx in -5..=5 {
                for dy in -5..=5 {
                    positions.push(MovementLocalPosition {
                        x: center
                            .x
                            .checked_add(dx)
                            .ok_or(DurabilityError::Unavailable)?,
                        y: center
                            .y
                            .checked_add(dy)
                            .ok_or(DurabilityError::Unavailable)?,
                        floor: center.floor,
                    });
                }
            }
            let objects = self
                .door
                .try_lock()
                .map_err(|_native_error| DurabilityError::Unavailable)?;
            let plan = crate::movement::monster_map::PreparedMonsterMapRead::prepare(
                &runtime, room, &objects, &positions,
            )
            .ok_or(DurabilityError::Unavailable)?;
            (
                pending,
                plan,
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation().get(),
            )
        };
        let mut context = (self, permit, plan, room, native, Arc::clone(&pending));
        self.primal_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction; use crate::durability::spell_item_transaction::begin_spell_owner_transaction;
                    let (admission, permit, plan, room, native, pending) = context;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = assert_spell_item_scope_in_transaction(
                        &mut tx,
                        permit,
                        admission.root,
                        admission.character,
                        admission.holder,
                        scope,
                        generation,
                    )
                    .await
                    .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error)?;
                    #[cfg(any(test, feature = "test-support"))]
                    if let Ok(Some((holder_ready, row_locked))) =
                        NORMAL_MAP_READ_GATE.try_with(|gate| gate.borrow_mut().take())
                    {
                        // This transaction already owns the holder and has proved its scope.
                        holder_ready
                            .send(())
                            .map_err(|_| DurabilityError::Unavailable)?;
                        row_locked.await.map_err(|_| DurabilityError::Unavailable)?;
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    NORMAL_MAP_READ_EPOCH.fetch_add(1, Ordering::Relaxed);
                    let read = plan
                        .read(&mut tx, &authority)
                        .await
                        .ok_or(DurabilityError::Unavailable)?;
                    {
                        let mut runtime = admission.runtime.lock().await;
                        let mut states = admission
                            .states
                            .spell_states
                            .try_lock()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let objects = admission
                            .door
                            .try_lock()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        if !pending.batch().current_for(&runtime)
                            || !states
                                .primal_callbacks
                                .normal
                                .as_ref()
                                .is_some_and(|current| Arc::ptr_eq(current, pending))
                            || admission
                                .states
                                .attack
                                .try_lock()
                                .map_err(|_| DurabilityError::Unavailable)?
                                .kills()
                                .core_head()
                                .map_err(|_| DurabilityError::Unavailable)?
                                .is_some()
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        let view = read
                            .into_current_view(&runtime, room, &objects, native)
                            .ok_or(DurabilityError::Unavailable)?;
                        if !pending.source_known() {
                            publish_source(&mut runtime, &mut states, room, native, &view, pending)
                                .map_err(|_| DurabilityError::Unavailable)?;
                        }
                    }
                    tx.rollback().await?;
                    Ok(())
                })
            })
            .await?;
        self.finish_primal_normal_deadlines(permit, &pending).await
    }

    pub async fn finish_primal_normal_deadlines(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        pending: &Arc<PendingNormalPrimal>,
    ) -> Result<(), DurabilityError> {
        for _ in 0..256 {
            if self
                .drain_primal_retained_through(
                    permit,
                    None,
                    pending.batch().observed_at_us(),
                    self.owner_now().get(),
                )
                .await?
            {
                pending.due_known.store(true, Ordering::Release);
                return Ok(());
            }
        }
        Err(DurabilityError::Unavailable)
    }
}

#[allow(clippy::result_unit_err)]
pub fn publish_source(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &crate::movement::monster_map::MonsterMap,
    pending: &PendingNormalPrimal,
) -> Result<(), ()> {
    let now = pending.batch().observed_at_us();
    let census = runtime.positioned_actor_census().map_err(|_| ())?;
    let retained = states.primal_callbacks.retained_owner();
    let mut owner = retained.try_lock().map_err(|_| ())?;
    if owner
        .content
        .is_some_and(|content| content != native.source_digest())
    {
        return Err(());
    }
    if owner.think.centre().is_none()
        && !census
            .iter()
            .any(|(_, position, session)| session.is_some() && in_room(position.position()))
    {
        pending.source_known.store(true, Ordering::Release);
        return Ok(());
    }
    let boss = match owner.boss {
        Some(actor) => actor,
        None => {
            let bosses = census
                .iter()
                .filter(|(actor, position, session)| {
                    session.is_none()
                        && in_room(position.position())
                        && runtime.matches_live_creature_identity(
                            *actor,
                            primal::PRIMAL_MENACE_KEY.as_bytes(),
                        )
                        && runtime
                            .companion_snapshot(*actor)
                            .is_ok_and(|snapshot| snapshot.state.master.is_none())
                        && runtime.native_summon_master(*actor).is_none()
                })
                .map(|(actor, ..)| *actor)
                .collect::<Vec<_>>();
            if bosses.len() != 1 {
                return Err(());
            }
            bosses[0]
        }
    };
    let Some(snapshot) = source_snapshot_or_skip(runtime, boss, pending)? else {
        // Recheck after the SQL wait as well; a cancelled/resumed turn may
        // observe a real retirement after its immutable plan was prepared.
        pending.source_known.store(true, Ordering::Release);
        return Ok(());
    };
    if !in_room(snapshot.position) {
        return Err(());
    }
    let root = GameplayDecisionRoot::from_bytes(
        Sha256::new()
            .chain_update(b"srx3:primal:callbacks:v1")
            .chain_update(native.source_digest())
            .chain_update(boss.placement_identity())
            .finalize()
            .into(),
    );
    let source_ms = (now / 1_000_000) * 1000;
    let shares = runtime
        .borrow_combat_death()
        .current_session_damage_shares(boss)
        .map_err(|_| ())?;
    let levels = shares
        .iter()
        .filter(|share| share.total > 0)
        .filter_map(|share| {
            let session = share.session?;
            census.iter().find_map(|(actor, _, bound)| {
                if *bound != Some(session) {
                    return None;
                }
                let lease = runtime.bound_attacker_lease(*actor, session).ok()?;
                (lease.character_id() == share.character
                    && Some(lease.generation()) == share.lease_generation)
                    .then(|| runtime.hazard_level(*actor, session))
                    .flatten()
            })
        })
        .collect::<Vec<_>>();
    let positions = owner
        .beasts
        .iter()
        .filter_map(|(id, actor)| {
            runtime
                .companion_snapshot(*actor)
                .ok()
                .filter(|snapshot| snapshot.health > 0)
                .map(|snapshot| (*id, snapshot.position))
        })
        .collect::<Vec<_>>();
    let center = owner.think.centre().unwrap_or(snapshot.position);
    let radius = i32::try_from(primal::SPAWN_RADIUS_TILES).map_err(|_| ())?;
    let registered = runtime
        .source_registered_tile_actor_positions()
        .map_err(|_| ())?;
    let mut candidate_facts = std::collections::BTreeMap::new();
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            let at = MovementLocalPosition {
                x: center.x.checked_add(dx).ok_or(())?,
                y: center.y.checked_add(dy).ok_or(())?,
                floor: center.floor,
            };
            let surface = map.source_spawn_surface_admits(runtime, at).ok_or(())?;
            let occupied = registered.contains(&at);
            candidate_facts.insert((at.x, at.y, at.floor), surface && !occupied);
        }
    }
    let unavailable_candidate = std::cell::Cell::new(false);
    let mut next_think = owner.think.clone();
    let mut ordinal = 0;
    let effects = next_think
        .think(
            &PrimalMenaceThinkFacts {
                position: snapshot.position,
                now_ms: source_ms,
                health: u64::try_from(snapshot.health).map_err(|_| ())?,
                max_health: u64::try_from(snapshot.maximum_health).map_err(|_| ())?,
                damage_map_levels: &levels,
            },
            || draw(&root, now, &mut ordinal),
            |at| match candidate_facts.get(&(at.x, at.y, at.floor)) {
                Some(clear) => *clear,
                None => {
                    unavailable_candidate.set(true);
                    false
                }
            },
            |id| {
                positions
                    .iter()
                    .find_map(|(key, position)| (*key == id).then_some(*position))
            },
        )
        .map_err(|_| ())?;
    if unavailable_candidate.get() {
        return Err(());
    }
    let pods = effects
        .iter()
        .filter(|effect| {
            matches!(
                effect,
                PrimalMenaceEffect::ScheduledSpawn {
                    kind: WaveKind::Pod,
                    ..
                }
            )
        })
        .count();
    if states.primal_callbacks.pods.len() + pods > 32
        || owner.deferred.0.len() + effects.len() - pods > 128
    {
        return Err(());
    }
    let mut pod_callbacks = Vec::new();
    pod_callbacks.try_reserve_exact(pods).map_err(|_| ())?;
    let mut deferred = owner.deferred.clone();
    let mut next_id = owner.next_id;
    for mut effect in effects {
        if let PrimalMenaceEffect::ScheduledSpawn {
            kind: WaveKind::Pod,
            position,
            ..
        } = effect
        {
            next_id = next_id.checked_add(1).ok_or(())?;
            let callback=crate::durability::creature_source_items::PrimalPodCallback::from_current_native_wave(
                runtime,room,native,boss,position,next_id,now).map_err(|_|())?;
            pod_callbacks.push(Arc::new(callback));
            continue;
        }
        let offset = now / 1000 - source_ms;
        match &mut effect {
            PrimalMenaceEffect::SpawnSparkle { at_ms, .. }
            | PrimalMenaceEffect::ScheduledSpawn { at_ms, .. } => {
                *at_ms = at_ms.saturating_add(offset)
            }
            PrimalMenaceEffect::ReplaceWithFungosaurus { .. } => {}
        }
        deferred.enqueue_at(effect, now / 1000)?;
    }
    states
        .primal_callbacks
        .pods
        .try_reserve(pod_callbacks.len())
        .map_err(|_| ())?;
    owner.content = Some(native.source_digest());
    owner.boss = Some(boss);
    owner.think = next_think;
    owner.deferred = deferred;
    owner.next_id = next_id;
    states.primal_callbacks.pods.extend(pod_callbacks);
    pending.source_known.store(true, Ordering::Release);
    Ok(())
}

#[allow(clippy::result_unit_err)]
pub fn source_snapshot_or_skip(
    runtime: &ChannelRuntimeV1,
    boss: ExactActorRef,
    pending: &PendingNormalPrimal,
) -> Result<Option<oteryn_gameplay_entities::CompanionSnapshot>, ()> {
    let snapshot = current_source_snapshot(runtime, boss)?;
    if snapshot.is_none() {
        pending.source_known.store(true, Ordering::Release);
    }
    Ok(snapshot)
}

#[allow(clippy::result_unit_err)]
pub fn current_source_snapshot(
    runtime: &ChannelRuntimeV1,
    boss: ExactActorRef,
) -> Result<Option<oteryn_gameplay_entities::CompanionSnapshot>, ()> {
    runtime.owner_fence().map_err(|_| ())?;
    if boss.runtime_scope() != runtime.binding().runtime_scope()
        || boss.scope_generation() != runtime.binding().scope_generation()
    {
        return Err(());
    }
    match runtime.companion_snapshot_including_dead(boss) {
        Ok(snapshot) if snapshot.health > 0 => Ok(Some(snapshot)),
        Ok(_) => Ok(None),
        Err(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration
            | oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature,
        ) => Ok(None),
        Err(_) => Err(()),
    }
}
