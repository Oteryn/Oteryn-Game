//! Bounded source timers share the Channel source-owner loop and native carrier.

use crate::content::{CollisionClass, LogicalCell};
use crate::durability::quest_state::QuestCause;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::scheduler::add_event_deadline;
use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::{EntryFacts, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, matches, tile};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback, EncounterMonster, Position, SharedRitual,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::VecDeque;
pub mod shared_trial;

pub const MAX_TIMED_ENCOUNTERS: usize = 64;

pub const CLEANUP_RETRY_US: u64 = 100_000;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn prepare_encounter_offering(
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

    pub fn publish_encounter_offering(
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
    pub fn prepare_shared_ritual(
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
    pub fn publish_shared_ritual(&self, states: &ChannelSpellStates, mut memo: TimedEncounter) {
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

    pub fn attempt_ritual_spawn(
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
    pub fn schedule_timed_quest_encounter(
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
                    .and_then(|position| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                            position.position(),
                        )
                    })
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

    pub fn prepare_transient_spawn(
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

    pub fn publish_transient_spawn(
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
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MerchantCleanup {
    pub release_effect: u16,
    pub offering_effect: u16,
    pub loot: u16,
    pub barricade: u16,
    pub captive: u16,
    pub loot_us: u64,
    pub effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static MERCHANT_CLEANUP: std::sync::LazyLock<MerchantCleanup> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/merchant-cleanup.json"
        ))
        .expect("invalid merchant-cleanup content")
    });

#[test]
pub fn loads_merchant_cleanup() {
    assert!(MERCHANT_CLEANUP.loot != MERCHANT_CLEANUP.captive);
}
