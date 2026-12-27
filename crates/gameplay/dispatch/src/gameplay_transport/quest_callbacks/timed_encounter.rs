//! Bounded source timers share the Channel source-owner loop and native carrier.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::map::{
    facts::QuestCallbackProjection,
    view::{EntryFacts, EntrySource, MapFacts},
};

pub(super) mod shared_trial;

use world_callbacks::EncounterMonster;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::timed_encounter::{MAX_TIMED_ENCOUNTERS};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::timed_encounter::{
    CLEANUP_RETRY_US, MERCHANT_CLEANUP,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_encounter_offering(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        session: GameSessionId,
    ) -> UseDisposition {
        self.quests()
            .prepare_encounter_offering(runtime, map, callback, key, revision, session)
    }

    pub(super) fn publish_encounter_offering(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        key: u64,
        revision: u64,
        wake: &tokio::sync::Notify,
    ) {
        self.quests()
            .publish_encounter_offering(runtime, map, key, revision, wake);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_shared_ritual(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        cause: QuestCause,
    ) -> Result<TimedEncounter, UseDisposition> {
        self.quests()
            .prepare_shared_ritual(runtime, actor, map, callback, key, revision, cause)
    }

    pub(super) fn publish_shared_ritual(&self, states: &ChannelSpellStates, memo: TimedEncounter) {
        self.quests().publish_shared_ritual(states, memo);
    }

    fn attempt_ritual_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        monster: &EncounterMonster,
        effect: u16,
    ) {
        self.quests()
            .attempt_ritual_spawn(runtime, map, monster, effect);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn schedule_timed_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        self.quests().schedule_timed_quest_encounter(
            runtime, states, actor, session, map, callback, key, revision, after, projection,
        )
    }

    pub(super) fn prepare_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        source: Position,
    ) -> Result<(MovementLocalPosition, i64), UseDisposition> {
        self.quests()
            .prepare_transient_spawn(runtime, map, callback, source)
    }

    pub(super) fn publish_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &BundleMap,
        callback: &Callback,
        prepared: (MovementLocalPosition, i64),
    ) {
        self.quests()
            .publish_transient_spawn(runtime, states, map, callback, prepared);
    }

    pub(in crate::gameplay_transport) async fn drain_quest_encounter_deadlines(&self) {
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        let mut runtime = self.runtime.lock().await;
        self.drain_temporary_quest_creatures(&mut runtime);
        let Some(map) = self.bundle_map() else { return };
        if runtime.owner_fence().is_err()
            || self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| {
                    native.source_digest() != runtime.content_pin().server_artifact_digest()
                })
        {
            return;
        }
        let mut states = self.states.spell_states.lock().await;
        states
            .encounter_phases
            .retire_empty_cradle(&mut runtime, &states);
        self.expire_regional_visits(&mut runtime, &mut states, map);
        self.drain_shared_trials(&mut runtime, &mut states, map, self.owner_now().get());
        self.drain_encounter_recovery(&mut runtime, &mut states, map);
        self.retry_follow_up_waves(&mut runtime, &mut states, map);
        self.update_demon_helmet_walls(&mut runtime, &mut states, map, true);
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return;
        };
        let now = self.owner_now().get();
        let content = runtime.content_pin().server_artifact_digest();
        let scope = runtime.encounter_owner_scope();
        let base = map.overlay.base().digest();
        let is_current = |memo: &TimedEncounter| {
            // A transient spawn owns only its exact actors until its lifetime ends.
            if memo.callback.effects.transient_spawn.is_some() {
                return memo.scope == scope;
            }
            memo.content == content
                && memo.map == base
                && memo.scope == scope
                && (memo.latch.is_some()
                    || memo.callback.starts_merchant_wave()
                    || map.facts.object_revision(memo.key) == memo.revision)
        };
        pending.run_due(now, is_current, |deadline, memo| {
            if memo.group.is_some() {
                // The admitted Annihilator group is moved at its deadline; a busy
                // carrier retries on a later owner turn.
                return (!self.transfer_annihilator_group(
                    &mut runtime,
                    &mut states,
                    map,
                    memo,
                    now,
                ))
                .then(|| now.saturating_add(CLEANUP_RETRY_US).max(deadline));
            }
            if memo.latch.is_some() {
                if self.tick_shared_latch(&mut runtime, &mut states, map, memo, now) {
                    return None;
                }
                return memo.latch_due_us();
            }
            if memo.callback.effects.transient_spawn.is_some() {
                super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                return None;
            }
            if let Some(ritual) = &memo.callback.effects.shared_ritual {
                while memo
                    .ritual_waves
                    .front()
                    .is_some_and(|(due, _)| *due <= now)
                {
                    if let Some((_, monsters)) = memo.ritual_waves.pop_front() {
                        for monster in monsters {
                            self.attempt_ritual_spawn(
                                &mut runtime,
                                map,
                                &monster,
                                ritual.spawn_effect,
                            );
                        }
                    }
                }
                // The drained memo remains the Channel cooldown until its reset.
                return match memo.ritual_waves.front() {
                    Some((due, _)) => Some(*due),
                    None => (now < memo.reset_at).then_some(memo.reset_at),
                };
            }
            let encounter = memo.callback.effects.encounter.as_ref()?;
            if let Some(exit) = encounter.timing.and_then(|timing| timing.eject_to) {
                if self.eject_solo_room(&mut runtime, &mut states, map, encounter, exit) {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    return None;
                }
                memo.reset_at = now.saturating_add(CLEANUP_RETRY_US);
                return Some(memo.reset_at);
            }
            if let Some(loot) = &mut memo.merchant_loot {
                let Ok(records) = self.states.quest_callbacks.records.lock() else {
                    return Some(deadline);
                };
                loot.retain(|&(pos, key)| {
                    if records.values().any(|record| record.key == key) {
                        return true;
                    }
                    !map.facts
                        .remove_movement_item(pos, key, MERCHANT_CLEANUP.loot)
                        && super::captured_merchant(map, key).is_some()
                });
                if loot.is_empty() {
                    return None;
                }
                return Some(now.saturating_add(CLEANUP_RETRY_US));
            }
            if memo.callback.starts_merchant_wave() && now >= memo.reset_at {
                if let Some((pos, key)) = map.facts.merchant_barricade(memo.key) {
                    if !map
                        .facts
                        .remove_movement_item(pos, key, MERCHANT_CLEANUP.barricade)
                    {
                        // A reserved entrance can settle before the next cleanup turn.
                        memo.reset_at = now.saturating_add(CLEANUP_RETRY_US);
                        return Some(memo.reset_at);
                    }
                    map.facts.emit_movement_effect(pos, MERCHANT_CLEANUP.effect);
                }
                for actor in &memo.spawned {
                    if let Some(pos) = runtime
                        .read_actor_position(*actor)
                        .ok()
                        .and_then(|snapshot| native(snapshot.position()))
                    {
                        map.facts
                            .emit_movement_effect(pos, MERCHANT_CLEANUP.release_effect);
                    }
                }
                super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                let mut loot = Vec::new();
                for x in encounter.room_min.x..=encounter.room_max.x {
                    for y in encounter.room_min.y..=encounter.room_max.y {
                        let pos = TilePos {
                            x,
                            y,
                            floor: encounter.room_min.floor,
                        };
                        for entry in map.facts.movement_items(pos) {
                            let EntrySource::Added(id) = entry.source else {
                                continue;
                            };
                            let key = id.get();
                            if entry.facts.appearance_id == MERCHANT_CLEANUP.loot
                                || (entry.facts.appearance_id == MERCHANT_CLEANUP.captive
                                    && map.facts.compare_transform_movement_item(
                                        key,
                                        map.facts.object_revision(key),
                                        MERCHANT_CLEANUP.loot,
                                    ))
                            {
                                loot.push((pos, key));
                            }
                        }
                    }
                }
                let due = now.saturating_add(MERCHANT_CLEANUP.loot_us);
                memo.merchant_loot = Some(loot);
                return Some(due);
            }
            if memo.callback.shared_encounter_offering().is_some() {
                if now >= memo.reset_at {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    return None;
                }
                if memo.despawn_at.is_some_and(|due| now >= due) {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    memo.despawn_at = None;
                    return Some(memo.reset_at);
                }
            }
            let Ok(census) = runtime.current_live_creature_census() else {
                return Some(deadline);
            };
            if now >= memo.reset_at {
                if oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(
                    &memo.callback,
                ) {
                    // Personal trials own only their exact spawns, never unrelated room actors.
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    return None;
                }
                let pair = memo.callback.lever?;
                let Some(restore) = map.facts.quest_callback_replacement(memo.key, pair[0]) else {
                    return Some(memo.reset_at);
                };
                let mound = oteryn_gameplay_quests::quest::world_callbacks::spike_mound::chances(
                    &memo.callback,
                )
                .is_some();
                // Mound decay restores the tile independently of the summoned creature.
                for actor in census.into_iter().filter(|_| !mound) {
                    let in_room = runtime
                        .read_actor_position(actor)
                        .ok()
                        .and_then(|snapshot| native(snapshot.position()))
                        .is_some_and(|position| {
                            position.floor == encounter.room_min.floor
                                && (encounter.room_min.x..=encounter.room_max.x)
                                    .contains(&position.x)
                                && (encounter.room_min.y..=encounter.room_max.y)
                                    .contains(&position.y)
                        });
                    if in_room {
                        let _ = runtime.remove_encounter_actor(actor);
                    }
                }
                return (!map.facts.apply_quest_callback(
                    memo.key,
                    memo.revision,
                    restore,
                    &[],
                    &[],
                    true,
                    None,
                ))
                .then_some(memo.reset_at);
            }
            // Source Game.createMonster attempts once at its due instant. An occupied/full
            // room does not invent a successful spawn or retry after the source deadline.
            let merchant_wave = memo.callback.starts_merchant_wave();
            let mut monsters = Vec::new();
            let mut admissible = true;
            for monster in &encounter.monsters {
                let at = local(monster.position);
                if self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) != Ok(CollisionClass::Walkable)
                    || map.facts.quest_callback_blocked(
                        map.overlay.base(),
                        tile(monster.position),
                        false,
                    )
                    || runtime.positioned_melee_census().map_or(true, |census| {
                        census
                            .iter()
                            .any(|(_, position, _)| position.position() == at)
                    })
                {
                    if merchant_wave {
                        continue;
                    }
                    admissible = false;
                    break;
                }
                let Ok(policy) = runtime.companion_policy(&monster.creature) else {
                    admissible = false;
                    break;
                };
                monsters.push((monster.creature.as_str(), policy.maximum_health, at));
            }
            if merchant_wave {
                // Crystal attempts each of the seven placements independently.
                for monster in monsters {
                    if let Ok(spawned) = runtime.commit_quest_creature_spawn(&[monster]) {
                        memo.spawned.extend(spawned);
                    }
                }
            } else if admissible && let Ok(spawned) = runtime.commit_quest_creature_spawn(&monsters)
            {
                memo.spawned = spawned;
            }
            Some(memo.despawn_at.unwrap_or(memo.reset_at))
        });
        // Death/despawn and source cleanup release only their source-owned ladder.
        super::monsters::settle_authored_monster_puzzles(&runtime, map);
    }

    fn eject_solo_room(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        encounter: &world_callbacks::Encounter,
        exit: world_callbacks::Position,
    ) -> bool {
        let Ok(census) = runtime.positioned_melee_census() else {
            return false;
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        for (actor, at, session) in census {
            let Some(session) =
                session.filter(|_| super::encounter::room_contains(encounter, at.position()))
            else {
                continue;
            };
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                &self.movement_cells,
                actor,
                session,
                at,
                local(exit),
                &closed,
            ) else {
                return false;
            };
            players.push((actor, session, at));
            proofs.push(proof);
        }
        if !players.is_empty() {
            let Ok(snapshots) = runtime.commit_quest_relocation(proofs, || true) else {
                return false;
            };
            self.project_encounter_movements(runtime, states, map, players, snapshots);
        }
        true
    }
}
