//! Bounded source timers share the Channel source-owner loop and native carrier.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::map::{
    facts::QuestCallbackProjection,
    view::{EntryFacts, EntrySource, MapFacts},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

use std::collections::VecDeque;
use world_callbacks::{EncounterMonster, SharedRitual};

pub(super) mod shared_trial;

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
    spawn_at: u64,
    pub(super) reset_at: u64,
    attempted_spawn: bool,
    offering_count: Option<u16>,
    despawn_at: Option<u64>,
    pub(super) spawned: Vec<ExactActorRef>,
    pub(super) latch: Option<super::shared_latch::LatchRun>,
    merchant_loot: Option<(u64, Vec<(TilePos, u64)>)>,
    ritual_waves: VecDeque<(u64, Vec<EncounterMonster>)>,
}
impl TimedEncounter {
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
            spawn_at: 0,
            reset_at,
            attempted_spawn: true,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: Some(latch),
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        }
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
            spawn_at: due,
            reset_at: due,
            attempted_spawn: true,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: None,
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
        self.callback.shared_encounter_offering().is_none()
            && now < self.reset_at
            && self.scope == runtime.encounter_owner_scope()
            && self.content == runtime.content_pin().server_artifact_digest()
            && self.map == map.overlay.base().digest()
            && self.revision == map.facts.object_revision(self.key)
            && self
                .participant
                .is_none_or(|participant| participant == (actor, session))
            && self
                .callback
                .effects
                .encounter
                .as_ref()
                .is_some_and(|room| super::encounter::room_contains(room, position))
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        if self.offering_count.is_some() {
            None
        } else if let Some(latch) = &self.latch {
            Some(latch.warning.unwrap_or(self.reset_at))
        } else if let Some((deadline, _)) = self.ritual_waves.front() {
            Some(*deadline)
        } else if let Some((deadline, _)) = &self.merchant_loot {
            Some(*deadline)
        } else if self.attempted_spawn {
            Some(self.despawn_at.unwrap_or(self.reset_at))
        } else {
            Some(self.spawn_at)
        }
    }

    fn contribute(&mut self, now: u64) {
        let Some((count, timing)) = self.offering_count.as_mut().zip(
            self.callback
                .effects
                .encounter
                .as_ref()
                .and_then(|encounter| encounter.timing),
        ) else {
            return;
        };
        let Some(rule) = timing.shared_offerings else {
            return;
        };
        *count += 1;
        if *count == rule.threshold {
            self.offering_count = None;
            self.spawn_at = now.saturating_add(u64::from(timing.spawn_after_ms) * 1_000);
            self.despawn_at = Some(
                self.spawn_at
                    .saturating_add(u64::from(rule.despawn_after_ms) * 1_000),
            );
            self.reset_at = now.saturating_add(u64::from(timing.reset_after_ms) * 1_000);
        }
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
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve(1).is_err() {
            return UseDisposition::Exhausted;
        }
        pending.push(TimedEncounter {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            spawn_at: 0,
            reset_at: 0,
            attempted_spawn: false,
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
        let reached_threshold = {
            let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
                return;
            };
            let Some(memo) = pending.iter_mut().find(|memo| {
                memo.key == key
                    && memo.revision == revision
                    && memo.offering_count.is_some()
                    && memo.scope == runtime.encounter_owner_scope()
                    && memo.map == map.overlay.base().digest()
                    && memo.content == runtime.content_pin().server_artifact_digest()
            }) else {
                return;
            };
            // Crystal's globalStorageTable is process-local. An offering credits
            // this live Channel owner, while its item retirement stays durable.
            memo.contribute(self.owner_now().get());
            memo.offering_count.is_none()
        };
        if let Some((pos, _)) = crate::map::view::placement_of(key) {
            map.facts.emit_movement_effect(pos, 14);
            if reached_threshold && let Ok(census) = runtime.positioned_melee_census() {
                for (_, position, session) in census {
                    if let (Some(session), Some(at)) = (session, native(position.position()))
                        && at.floor == pos.floor
                        && at.x.abs_diff(pos.x) <= 5
                        && at.y.abs_diff(pos.y) <= 5
                    {
                        self.states.chat.push_quest_feedback(
                            session,
                            "You feel a malevolent aura growing stronger!",
                        );
                    }
                }
            }
        }
        wake.notify_one();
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
        pending.retain(|memo| {
            !(memo.callback.effects.shared_ritual.is_some()
                && memo.ritual_waves.is_empty()
                && memo.reset_at <= now)
        });
        if pending.iter().any(|memo| memo.holds_source_key(key)) {
            return Err(UseDisposition::Occupied);
        }
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve(1).is_err() {
            return Err(UseDisposition::Exhausted);
        }
        let seed = SharedRitual::seed(
            actor.placement_identity(),
            command.game_session_id().as_bytes(),
            command.command_id().get(),
        );
        let mut waves = VecDeque::from([(0, vec![ritual.first.clone()])]);
        for (index, wave) in ritual.waves.iter().enumerate() {
            let monsters = ritual
                .positions(&seed, index as u8)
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
            spawn_at: 0,
            reset_at: u64::from(ritual.cooldown_ms) * 1000,
            attempted_spawn: true,
            offering_count: None,
            despawn_at: None,
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
            ritual_waves: waves,
        })
    }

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
        // Preparation reserved capacity in the same serialized Channel turn.
        if let Ok(mut pending) = self.states.quest_callbacks.timed.lock() {
            pending.push(memo);
            states.owner_wake.notify_one();
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the selected carried chamber owns one source timer"
    )]
    pub(super) fn prepare_resonance_chamber(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        cause: QuestCause,
    ) -> Result<Option<TimedEncounter>, UseDisposition> {
        let QuestCause::Use(command) = cause else {
            return Err(UseDisposition::Rejected);
        };
        let session = command.game_session_id();
        let census = runtime
            .positioned_melee_census()
            .map_err(|_| UseDisposition::Rejected)?;
        if census.iter().any(|(who, at, session)| {
            session.is_none()
                && runtime
                    .companion_snapshot(*who)
                    .is_ok_and(|creature| creature.health > 0)
                && native(at.position()).is_some_and(|at| {
                    callback.admits_direct_use(Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    })
                })
        }) {
            self.states
                .chat
                .push_quest_feedback(session, "You need kill all monsters");
            return Err(UseDisposition::Occupied);
        }
        let now = self.owner_now().get();
        let mut pending = self
            .states
            .quest_callbacks
            .timed
            .lock()
            .map_err(|_| UseDisposition::Rejected)?;
        if pending
            .iter()
            .any(|memo| memo.holds_source_key(key) && memo.reset_at > now)
        {
            self.states
                .chat
                .push_quest_feedback(session, "You need to wait");
            return Err(UseDisposition::Occupied);
        }
        let seed = SharedRitual::seed(
            actor.placement_identity(),
            session.as_bytes(),
            command.command_id().get(),
        );
        let draw = |wave: u8, index: u8, field: u8, bound: u16| {
            use sha2::{Digest, Sha256};
            let hash = Sha256::new()
                .chain_update(seed)
                .chain_update([wave, index, field])
                .finalize();
            (u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3]]) % u32::from(bound)) as u16
        };
        if draw(u8::MAX, 0, 0, 10001) < 7000 {
            return Ok(None);
        }
        let Some(native_content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Err(UseDisposition::Rejected);
        };
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve(1).is_err() {
            return Err(UseDisposition::Exhausted);
        }
        native_content
            .install_companion_policies(runtime)
            .map_err(|_| UseDisposition::Rejected)?;
        let mut waves = VecDeque::new();
        for (index, (creature, low, high)) in [
            ("oteryn:creature.silencer", 8, 15),
            ("oteryn:creature.silencer", 11, 18),
            ("oteryn:creature.silencer", 8, 15),
            ("oteryn:creature.sight_of_surrender", 3, 8),
        ]
        .into_iter()
        .enumerate()
        {
            let wave = index as u8;
            let count = low + draw(wave, 0, 0, high - low + 1);
            runtime
                .companion_policy(creature)
                .map_err(|_| UseDisposition::Rejected)?;
            waves.push_back((
                60_000_000 * (index as u64 + 1),
                (0..count)
                    .map(|ordinal| EncounterMonster {
                        alternatives: Vec::new(),
                        position: Position {
                            x: 33637 + draw(wave, ordinal as u8, 1, 28),
                            y: 32516 + draw(wave, ordinal as u8, 2, 22),
                            floor: -5,
                        },
                        creature: creature.to_owned(),
                    })
                    .collect(),
            ));
        }
        Ok(Some(TimedEncounter {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            spawn_at: 0,
            reset_at: 30 * 60 * 1_000_000,
            attempted_spawn: true,
            offering_count: None,
            despawn_at: None,
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
            ritual_waves: waves,
        }))
    }

    fn attempt_ritual_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        monster: &EncounterMonster,
        effect: Option<u16>,
    ) -> Vec<ExactActorRef> {
        let origin = monster.position;
        let mut spawned = Vec::new();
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
                    if let Ok(actors) =
                        runtime.commit_quest_creature_spawn(&[(&monster.creature, health, at)])
                    {
                        spawned = actors;
                    }
                    break;
                }
            }
        }
        if let Some(effect) = effect {
            map.facts.emit_movement_effect(tile(origin), effect);
        }
        spawned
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
        let (Some(spawn_at), Some(reset_at), Some(next_revision)) = (
            now.checked_add(u64::from(timing.spawn_after_ms) * 1000),
            now.checked_add(u64::from(timing.reset_after_ms) * 1000),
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
            || pending.try_reserve(1).is_err()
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
        pending.push(TimedEncounter {
            callback: callback.clone(),
            key,
            revision: next_revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: personal.then_some((actor, session)),
            spawn_at,
            reset_at,
            attempted_spawn: false,
            offering_count: None,
            despawn_at: None,
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        });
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
            || !self.quest_spawn_cell_available(runtime, map, position)
        {
            return Err(UseDisposition::Occupied);
        }
        let mut pending = self
            .states
            .quest_callbacks
            .timed
            .lock()
            .map_err(|_| UseDisposition::Rejected)?;
        if pending.len() >= MAX_TIMED_ENCOUNTERS || pending.try_reserve(1).is_err() {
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
        pending.push(TimedEncounter {
            callback: callback.clone(),
            key: 0,
            revision: 0,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            spawn_at: now,
            reset_at: now.saturating_add(u64::from(spawn.lifetime_ms) * 1_000),
            attempted_spawn: true,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: None,
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        });
        states.owner_wake.notify_one();
    }

    pub(in crate::gameplay_transport) async fn drain_quest_encounter_deadlines(&self) {
        let Some(_permit) = self.spell_lane_permit().await else {
            return;
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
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
        {
            let mut states = self.states.spell_states.lock().await;
            self.expire_regional_visits(&mut runtime, &mut states, map);
        }
        self.drain_encounter_recovery(&mut runtime, &mut states, map);
        let now = self.owner_now().get();
        self.drain_encounter_visits(&mut runtime, &mut states, map, now);
        self.drain_shared_trials(&mut runtime, &mut states, map, now);
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return;
        };
        let mut index = 0;
        while index < pending.len() {
            let memo = &mut pending[index];
            if memo.callback.effects.transient_spawn.is_some() {
                if memo.scope != runtime.encounter_owner_scope() {
                    pending.remove(index);
                } else if now >= memo.reset_at {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    pending.remove(index);
                } else {
                    index += 1;
                }
                continue;
            }
            if memo.content != runtime.content_pin().server_artifact_digest()
                || memo.map != map.overlay.base().digest()
                || memo.scope != runtime.encounter_owner_scope()
                || (memo.latch.is_none()
                    && !memo.callback.starts_merchant_wave()
                    && map.facts.object_revision(memo.key) != memo.revision)
            {
                pending.remove(index);
                continue;
            }
            if memo.next_due_us().is_none_or(|due| now < due) {
                index += 1;
                continue;
            }
            if memo.latch.is_some() {
                if self.tick_shared_latch(&mut runtime, &mut states, map, memo, now) {
                    pending.remove(index);
                } else {
                    index += 1;
                }
                continue;
            }
            let resonance = memo.callback.starts_resonance_chamber();
            if resonance || memo.callback.effects.shared_ritual.is_some() {
                if resonance && now >= memo.reset_at {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    pending.remove(index);
                    continue;
                }
                let ritual_effect = memo
                    .callback
                    .effects
                    .shared_ritual
                    .as_ref()
                    .map(|ritual| ritual.spawn_effect);
                while memo
                    .ritual_waves
                    .front()
                    .is_some_and(|(due, _)| *due <= now)
                {
                    if let Some((_, monsters)) = memo.ritual_waves.pop_front() {
                        for monster in monsters {
                            let actors = self.attempt_ritual_spawn(
                                &mut runtime,
                                map,
                                &monster,
                                ritual_effect,
                            );
                            if ritual_effect.is_none() {
                                memo.spawned.extend(actors);
                            }
                        }
                    }
                }
                if now >= memo.reset_at {
                    pending.remove(index);
                } else {
                    index += 1;
                }
                continue;
            }
            let Some(encounter) = &memo.callback.effects.encounter else {
                pending.remove(index);
                continue;
            };
            if let Some(exit) = encounter.timing.and_then(|timing| timing.eject_to) {
                if self.eject_solo_room(&mut runtime, &mut states, map, encounter, exit) {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    pending.remove(index);
                } else {
                    memo.reset_at = now.saturating_add(CLEANUP_RETRY_US);
                    index += 1;
                }
                continue;
            }
            if let Some((due, loot)) = &mut memo.merchant_loot {
                let Ok(records) = self.states.quest_callbacks.records.lock() else {
                    return;
                };
                loot.retain(|&(pos, key)| {
                    if records.values().any(|record| record.key == key) {
                        return true;
                    }
                    !map.facts.remove_movement_item(pos, key, 12189)
                        && super::captured_merchant(map, key).is_some()
                });
                if loot.is_empty() {
                    pending.remove(index);
                } else {
                    *due = now.saturating_add(CLEANUP_RETRY_US);
                    index += 1;
                }
                continue;
            }
            if memo.callback.starts_merchant_wave() && now >= memo.reset_at {
                if let Some((pos, key)) = map.facts.merchant_barricade(memo.key) {
                    if !map.facts.remove_movement_item(pos, key, 3682) {
                        // A reserved entrance can settle before the next cleanup turn.
                        memo.attempted_spawn = true;
                        memo.reset_at = now.saturating_add(CLEANUP_RETRY_US);
                        index += 1;
                        continue;
                    }
                    map.facts.emit_movement_effect(pos, 46);
                }
                for actor in &memo.spawned {
                    if let Some(pos) = runtime
                        .read_actor_position(*actor)
                        .ok()
                        .and_then(|snapshot| native(snapshot.position()))
                    {
                        map.facts.emit_movement_effect(pos, 45);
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
                            if entry.facts.appearance_id == 12189
                                || (entry.facts.appearance_id == 12187
                                    && map.facts.compare_transform_movement_item(
                                        key,
                                        map.facts.object_revision(key),
                                        12189,
                                    ))
                            {
                                loot.push((pos, key));
                            }
                        }
                    }
                }
                memo.merchant_loot = Some((now.saturating_add(300_000_000), loot));
                index += 1;
                continue;
            }
            if memo.callback.shared_encounter_offering().is_some() {
                if now >= memo.reset_at {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    pending.remove(index);
                    continue;
                }
                if memo.despawn_at.is_some_and(|due| now >= due) {
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    memo.despawn_at = None;
                    memo.attempted_spawn = true;
                    index += 1;
                    continue;
                }
            }
            let Ok(census) = runtime.current_live_creature_census() else {
                index += 1;
                continue;
            };
            if now >= memo.reset_at {
                if oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(
                    &memo.callback,
                ) {
                    // Personal trials own only their exact spawns, never unrelated room actors.
                    super::personal_trial::cleanup(&mut runtime, &mut memo.spawned);
                    pending.remove(index);
                    continue;
                }
                let Some(pair) = memo.callback.lever else {
                    pending.remove(index);
                    continue;
                };
                let Some(restore) = map.facts.quest_callback_replacement(memo.key, pair[0]) else {
                    index += 1;
                    continue;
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
                if map.facts.apply_quest_callback(
                    memo.key,
                    memo.revision,
                    restore,
                    &[],
                    &[],
                    true,
                    None,
                ) {
                    pending.remove(index);
                } else {
                    index += 1;
                }
                continue;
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
            memo.attempted_spawn = true;
            index += 1;
        }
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
