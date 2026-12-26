//! Bounded source timers share the Channel source-owner loop and native carrier.
use super::{scheduler::add_event_deadline, *};
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::map::{
    facts::QuestCallbackProjection,
    view::{EntryFacts, EntrySource, MapFacts},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

pub(super) mod shared_trial;

use std::collections::VecDeque;
use world_callbacks::{EncounterMonster, SharedRitual};

pub(super) const MAX_TIMED_ENCOUNTERS: usize = 64;
const CLEANUP_RETRY_US: u64 = 100_000;

pub(super) struct TimedEncounter {
    pub(super) callback: Callback,
    key: u64,
    revision: u64,
    content: [u8; 32],
    map: [u8; 32],
    scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    participant: Option<(ExactActorRef, GameSessionId)>,
    group: Option<Vec<(ExactActorRef, GameSessionId)>>,
    pub(super) reset_at: u64,
    offering_count: Option<u16>,
    despawn_at: Option<u64>,
    pub(super) spawned: Vec<ExactActorRef>,
    pub(super) latch: Option<super::shared_latch::LatchRun>,
    merchant_loot: Option<Vec<(TilePos, u64)>>,
    ritual_waves: VecDeque<(u64, Vec<EncounterMonster>)>,
}
impl TimedEncounter {
    pub(super) fn for_annihilator(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        participants: &[(ExactActorRef, GameSessionId)],
        now: u64,
    ) -> Option<Self> {
        let reset_at = now.checked_add(super::annihilator::transfer_after_us())?;
        Some(Self {
            callback: callback.clone(),
            key,
            revision: revision.checked_add(1)?,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: Some(participants.to_vec()),
            reset_at,
            offering_count: None,
            despawn_at: None,
            ritual_waves: VecDeque::new(),
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
        })
    }

    pub(super) fn encounter(&self) -> Option<&world_callbacks::Encounter> {
        self.callback.effects.encounter.as_ref()
    }

    pub(super) fn group_contains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.group
            .as_ref()
            .is_some_and(|group| group.contains(&(actor, session)))
    }

    pub(super) fn source_key(&self) -> u64 {
        self.key
    }

    pub(super) fn reset_at(&self) -> u64 {
        self.reset_at
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the committed room and its owner fences"
    )]
    pub(super) fn solo_room(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        participant: (ExactActorRef, GameSessionId),
        due: u64,
        spawned: Vec<ExactActorRef>,
    ) -> Self {
        Self {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: Some(participant),
            group: None,
            reset_at: due,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: None,
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        }
    }

    pub(super) fn for_latch(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        source: (u64, u64),
        spawned: Vec<ExactActorRef>,
        reset_at: u64,
        latch: super::shared_latch::LatchRun,
    ) -> Self {
        Self {
            callback: callback.clone(),
            key: source.0,
            revision: source.1,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: None,
            reset_at,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: Some(latch),
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        }
    }

    pub(super) fn holds_source_key(&self, key: u64) -> bool {
        (self.key == key
            && self.merchant_loot.is_none()
            && self.callback.effects.transient_spawn.is_none())
            || self
                .latch
                .as_ref()
                .is_some_and(|run| run.switches.iter().any(|(_, switch, _)| *switch == key))
    }

    pub(in crate::gameplay_transport) fn owns_lured_damselfly(
        &self,
        runtime: &ChannelRuntimeV1,
        entrant: (ExactActorRef, GameSessionId),
        creature: ExactActorRef,
        now: u64,
    ) -> bool {
        oteryn_gameplay_quests::quest::world_callbacks::personal_trial::damselfly_lure(
            &self.callback,
        ) && self.scope == runtime.encounter_owner_scope()
            && self.participant == Some(entrant)
            && now < self.reset_at
            && self.spawned.contains(&creature)
    }

    pub(super) fn overlaps_merchant_wave(&self, callback: &Callback) -> bool {
        if !self.callback.starts_merchant_wave()
            || !callback.starts_merchant_wave()
            || self.merchant_loot.is_some()
        {
            return false;
        }
        callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|room| self.overlaps_room(room))
    }

    pub(super) fn overlaps_solo_room(&self, room: &world_callbacks::Encounter) -> bool {
        self.callback
            .effects
            .encounter
            .as_ref()
            .and_then(|active| active.timing)
            .is_some_and(|timing| timing.eject_to.is_some())
            && self.overlaps_room(room)
    }

    fn overlaps_room(&self, requested: &world_callbacks::Encounter) -> bool {
        self.callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|active| {
                active.room_min.floor == requested.room_min.floor
                    && active.room_min.x <= requested.room_max.x
                    && requested.room_min.x <= active.room_max.x
                    && active.room_min.y <= requested.room_max.y
                    && requested.room_min.y <= active.room_max.y
            })
    }

    pub(super) fn contains_participant(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now: u64,
    ) -> bool {
        let participant = if self.group.is_some() {
            self.group_contains(actor, session)
        } else {
            now < self.reset_at
                && self
                    .participant
                    .is_none_or(|participant| participant == (actor, session))
        };
        self.callback.shared_encounter_offering().is_none()
            && participant
            && self.scope == runtime.encounter_owner_scope()
            && self.content == runtime.content_pin().server_artifact_digest()
            && self.map == map.overlay.base().digest()
            && self.revision == map.facts.object_revision(self.key)
            && self
                .encounter()
                .is_some_and(|room| super::encounter::room_contains(room, position))
    }

    fn latch_due_us(&self) -> Option<u64> {
        self.latch
            .as_ref()
            .map(|latch| latch.warning.unwrap_or(self.reset_at))
    }

    /// Count one committed shared offering. The threshold arms the spawn and
    /// returns its deadline for the owner scheduler.
    fn contribute(&mut self, now: u64) -> Option<u64> {
        let (count, timing) = self.offering_count.as_mut().zip(
            self.callback
                .effects
                .encounter
                .as_ref()
                .and_then(|encounter| encounter.timing),
        )?;
        let rule = timing.shared_offerings?;
        *count += 1;
        if *count != rule.threshold {
            return None;
        }
        self.offering_count = None;
        let spawn_at = now.saturating_add(u64::from(timing.spawn_after_ms) * 1_000);
        self.despawn_at = Some(spawn_at.saturating_add(u64::from(rule.despawn_after_ms) * 1_000));
        self.reset_at = now.saturating_add(u64::from(timing.reset_after_ms) * 1_000);
        Some(spawn_at)
    }
}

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
        let Ok(records) = self.states.quest_callbacks.records.lock() else {
            return UseDisposition::Rejected;
        };
        if records
            .values()
            .any(|record| record.key == key && record.session != session)
        {
            return UseDisposition::Occupied;
        }
        drop(records);
        let Some((encounter, native)) = callback.effects.encounter.as_ref().zip(
            self.active_generation
                .and_then(|active| active.native_gameplay()),
        ) else {
            return UseDisposition::Rejected;
        };
        if runtime.owner_fence().is_err()
            || native.install_companion_policies(runtime).is_err()
            || encounter
                .monsters
                .iter()
                .any(|m| runtime.companion_policy(&m.creature).is_err())
        {
            return UseDisposition::Rejected;
        }
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return UseDisposition::Rejected;
        };
        if let Some(memo) = pending.iter().find(|memo| memo.key == key) {
            return if memo.offering_count.is_some()
                && memo.revision == revision
                && memo.scope == runtime.encounter_owner_scope()
                && memo.map == map.overlay.base().digest()
                && memo.content == runtime.content_pin().server_artifact_digest()
            {
                UseDisposition::Committed
            } else {
                if let Some(message) = &callback.failure_message {
                    self.states.chat.push_quest_feedback(session, message);
                }
                UseDisposition::Occupied
            };
        }
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve_one().is_err() {
            return UseDisposition::Exhausted;
        }
        // Collecting offerings is not due until the threshold arms the spawn.
        pending.enqueue_parked(TimedEncounter {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: None,
            reset_at: u64::MAX,
            offering_count: Some(0),
            despawn_at: None,
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        });
        UseDisposition::Committed
    }

    pub(super) fn publish_encounter_offering(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        key: u64,
        revision: u64,
        wake: &tokio::sync::Notify,
    ) {
        let now = self.owner_now().get();
        if let Ok(mut pending) = self.states.quest_callbacks.timed.lock()
            && pending.reschedule_first(
                |memo| {
                    memo.key == key
                        && memo.revision == revision
                        && memo.offering_count.is_some()
                        && memo.scope == runtime.encounter_owner_scope()
                        && memo.map == map.overlay.base().digest()
                        && memo.content == runtime.content_pin().server_artifact_digest()
                },
                |memo| memo.contribute(now),
            )
        {
            if let Some((pos, _)) = crate::map::view::placement_of(key) {
                map.facts
                    .emit_movement_effect(pos, MERCHANT_CLEANUP.offering_effect);
            }
            wake.notify_one();
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "bind the ritual to its USE and Channel owner"
    )]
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
        let (Some(ritual), QuestCause::Use(command)) = (&callback.effects.shared_ritual, cause)
        else {
            return Err(UseDisposition::Rejected);
        };
        if !self.states.quest_callbacks.source_target_available(
            actor,
            command.game_session_id(),
            &cause,
            key,
            key,
        ) {
            return Err(UseDisposition::Occupied);
        }
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Err(UseDisposition::Rejected);
        };
        if runtime.owner_fence().is_err()
            || native.install_companion_policies(runtime).is_err()
            || std::iter::once(ritual.first.creature.as_str())
                .chain(ritual.waves.iter().map(|wave| wave.creature.as_str()))
                .any(|creature| runtime.companion_policy(creature).is_err())
        {
            return Err(UseDisposition::Rejected);
        }
        let now = self.owner_now().get();
        let mut pending = self
            .states
            .quest_callbacks
            .timed
            .lock()
            .map_err(|_| UseDisposition::Rejected)?;
        pending.cancel_where(|memo| {
            memo.callback.effects.shared_ritual.is_some()
                && memo.ritual_waves.is_empty()
                && memo.reset_at <= now
        });
        if pending.iter().any(|memo| memo.holds_source_key(key)) {
            return Err(UseDisposition::Occupied);
        }
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve_one().is_err() {
            return Err(UseDisposition::Exhausted);
        }
        let seed = SharedRitual::seed(
            actor.placement_identity(),
            command.game_session_id().as_bytes(),
            command.command_id().get(),
        );
        let mut waves = VecDeque::from([(0, vec![ritual.first.clone()])]);
        for (index, wave) in ritual.waves.iter().enumerate() {
            let Ok(index) = u8::try_from(index) else {
                return Err(UseDisposition::Rejected);
            };
            let monsters = ritual
                .positions(&seed, index)
                .map(|position| EncounterMonster {
                    alternatives: Vec::new(),
                    position,
                    creature: wave.creature.clone(),
                })
                .collect();
            waves.push_back((u64::from(wave.delay_ms) * 1000, monsters));
        }
        Ok(TimedEncounter {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: None,
            reset_at: u64::from(ritual.cooldown_ms) * 1000,
            offering_count: None,
            despawn_at: None,
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
            ritual_waves: waves,
        })
    }

    /// Waves are relative to the commit; the first one is due on the next owner turn.
    pub(super) fn publish_shared_ritual(
        &self,
        states: &ChannelSpellStates,
        mut memo: TimedEncounter,
    ) {
        let now = self.owner_now().get();
        memo.reset_at = now.saturating_add(memo.reset_at);
        for (deadline, _) in &mut memo.ritual_waves {
            *deadline = now.saturating_add(*deadline);
        }
        let due = memo
            .ritual_waves
            .front()
            .map_or(memo.reset_at, |(deadline, _)| *deadline);
        // Preparation reserved capacity in the same serialized Channel turn.
        if let Ok(mut pending) = self.states.quest_callbacks.timed.lock() {
            pending.enqueue(due, memo);
            states.owner_wake.notify_one();
        }
    }

    fn attempt_ritual_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        monster: &EncounterMonster,
        effect: u16,
    ) {
        let origin = monster.position;
        if let Ok(policy) = runtime.companion_policy(&monster.creature)
            && let Ok(census) = runtime.positioned_melee_census()
        {
            let health = policy.maximum_health;
            // Crystal's normal placement tries the requested tile, then adjacent tiles.
            let nearby = [
                (0, 0),
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ];
            for (dx, dy) in nearby {
                let (Some(x), Some(y)) = (
                    origin.x.checked_add_signed(dx),
                    origin.y.checked_add_signed(dy),
                ) else {
                    continue;
                };
                let position = Position { x, y, ..origin };
                let at = local(position);
                if self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                    && !map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), tile(position), false)
                    && !census
                        .iter()
                        .any(|(_, occupied, _)| occupied.position() == at)
                {
                    let _ = runtime.commit_quest_creature_spawn(&[(&monster.creature, health, at)]);
                    break;
                }
            }
        }
        map.facts.emit_movement_effect(tile(origin), effect);
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the held native USE occurrence owns one source timer"
    )]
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
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        let Some(timing) = encounter.timing else {
            return UseDisposition::Rejected;
        };
        let personal =
            oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(callback);
        let merchant = callback.starts_merchant_wave()
            && matches!(
                projection,
                Some(QuestCallbackProjection::MerchantTrap {
                    barricade: Some(_),
                    ..
                })
            );
        if callback.lever.is_none() && !personal && !merchant {
            return UseDisposition::Rejected;
        }
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return UseDisposition::Rejected;
        };
        // Bind the authoritative artifact before looking up a native creature. A
        // source switch must not depend on an unrelated summon/AI initialization.
        if native.install_companion_policies(runtime).is_err() {
            return UseDisposition::Rejected;
        }
        if !encounter.players.is_empty()
            || states
                .get(runtime, actor, session)
                .is_none_or(|state| state.character_facts().level < encounter.minimum_level)
            || runtime.owner_fence().is_err()
            || callback.lever.is_some_and(|pair| {
                map.facts.quest_callback_replacement(key, pair[0]).is_none()
                    || map.facts.quest_callback_replacement(key, pair[1]).is_none()
            })
            || encounter
                .monsters
                .iter()
                .any(|monster| runtime.companion_policy(&monster.creature).is_err())
        {
            return UseDisposition::Rejected;
        }
        let now = self.owner_now().get();
        // The authored spawn may represent synchronous source work queued for
        // the next owner turn. The reset is a delayed callback.
        let (Some(spawn_at), Some(reset_at), Some(next_revision)) = (
            now.checked_add(u64::from(timing.spawn_after_ms) * 1000),
            add_event_deadline(now, timing.reset_after_ms),
            revision.checked_add(1),
        ) else {
            return UseDisposition::Exhausted;
        };
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return UseDisposition::Rejected;
        };
        if pending.len() >= MAX_TIMED_ENCOUNTERS
            || pending.iter().any(|pending| {
                pending.holds_source_key(key) || pending.overlaps_merchant_wave(callback)
            })
            || pending.try_reserve_one().is_err()
        {
            return UseDisposition::Exhausted;
        }
        if !map.facts.apply_quest_callback(
            key,
            revision,
            after,
            &[],
            &[],
            false,
            if merchant { projection } else { None },
        ) {
            return UseDisposition::Rejected;
        }
        // A successful mound encounter returns before the ordinary effect publisher.
        if let Some(magic) = &callback.effects.magic
            && oteryn_gameplay_quests::quest::world_callbacks::spike_mound::chances(callback)
                .is_some()
            && let Some(position) = magic.position.map(tile).or_else(|| {
                runtime
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|position| super::native(position.position()))
            })
        {
            map.facts.emit_movement_effect(position, magic.effect);
        }
        pending.enqueue(
            spawn_at,
            TimedEncounter {
                callback: callback.clone(),
                key,
                revision: next_revision,
                content: runtime.content_pin().server_artifact_digest(),
                map: map.overlay.base().digest(),
                scope: runtime.encounter_owner_scope(),
                participant: personal.then_some((actor, session)),
                group: None,
                reset_at,
                offering_count: None,
                despawn_at: None,
                spawned: Vec::new(),
                latch: None,
                merchant_loot: None,
                ritual_waves: VecDeque::new(),
            },
        );
        states.owner_wake.notify_one();
        UseDisposition::Committed
    }

    pub(super) fn prepare_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        source: Position,
    ) -> Result<(MovementLocalPosition, i64), UseDisposition> {
        let spawn = callback
            .effects
            .transient_spawn
            .as_ref()
            .ok_or(UseDisposition::Rejected)?;
        let position = spawn.position(source).ok_or(UseDisposition::NotPossible)?;
        let at = local(position);
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(UseDisposition::Rejected)?;
        native
            .install_companion_policies(runtime)
            .map_err(|_| UseDisposition::Rejected)?;
        let policy = runtime
            .companion_policy(&spawn.creature)
            .map_err(|_| UseDisposition::Rejected)?;
        if map.facts.house_tile(tile(source))
            || map.facts.house_tile(tile(position))
            || map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(position), false)
            || self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) != Ok(CollisionClass::Walkable)
            || runtime.positioned_melee_census().map_or(true, |census| {
                census
                    .iter()
                    .any(|(_, position, _)| position.position() == at)
            })
        {
            return Err(UseDisposition::Occupied);
        }
        let mut pending = self
            .states
            .quest_callbacks
            .timed
            .lock()
            .map_err(|_| UseDisposition::Rejected)?;
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve_one().is_err() {
            return Err(UseDisposition::Exhausted);
        }
        Ok((at, policy.maximum_health))
    }

    pub(super) fn publish_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &BundleMap,
        callback: &Callback,
        prepared: (MovementLocalPosition, i64),
    ) {
        let Some(spawn) = &callback.effects.transient_spawn else {
            return;
        };
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return;
        };
        let now = self.owner_now().get();
        let Ok(spawned) =
            runtime.commit_quest_creature_spawn(&[(&spawn.creature, prepared.1, prepared.0)])
        else {
            return;
        };
        let reset_at = now.saturating_add(u64::from(spawn.lifetime_ms) * 1_000);
        pending.enqueue(
            reset_at,
            TimedEncounter {
                callback: callback.clone(),
                key: 0,
                revision: 0,
                content: runtime.content_pin().server_artifact_digest(),
                map: map.overlay.base().digest(),
                scope: runtime.encounter_owner_scope(),
                participant: None,
                reset_at,
                offering_count: None,
                despawn_at: None,
                spawned,
                group: None,
                latch: None,
                merchant_loot: None,
                ritual_waves: VecDeque::new(),
            },
        );
        states.owner_wake.notify_one();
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MerchantCleanup {
    release_effect: u16,
    offering_effect: u16,
    loot: u16,
    barricade: u16,
    captive: u16,
    loot_us: u64,
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static MERCHANT_CLEANUP: std::sync::LazyLock<MerchantCleanup> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/merchant-cleanup.json"
    ))
    .expect("invalid merchant-cleanup content")
});

#[test]
fn loads_merchant_cleanup() {
    assert!(MERCHANT_CLEANUP.loot != MERCHANT_CLEANUP.captive);
}
